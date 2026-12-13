use super::ActorCapsule;
use crate::assets::VfxGroundHit;
use glam::{DVec3, Vec3};

impl ActorCapsule {
    /// First entering contact of a swept sphere. AVFX uses a point (radius zero).
    /// Ignore exits so a particle born inside the body can leave it.
    pub fn sweep(self, start: Vec3, end: Vec3, radius: f32) -> Option<VfxGroundHit> {
        if radius < 0. || self.radius <= 0. {
            return None;
        }
        let padding = Vec3::splat(self.radius + radius);
        if (self.start.min(self.end) - padding)
            .cmpgt(start.max(end))
            .any()
            || (self.start.max(self.end) + padding)
                .cmplt(start.min(end))
                .any()
        {
            return None;
        }
        let r = f64::from(self.radius) + f64::from(radius);
        let start = start.as_dvec3();
        let d = end.as_dvec3() - start;
        let a = self.start.as_dvec3();
        let axis = self.end.as_dvec3() - a;
        let m = start - a;
        let len = axis.length();
        let u = axis.normalize_or_zero();
        let h = m.dot(u);
        let dh = d.dot(u);
        // Solve the smaller root on the infinite cylinder and the two
        // spheres, clipping each to its own interval along the capsule.
        let root = |p: DVec3, v: DVec3| {
            let b = p.dot(v);
            let aa = v.length_squared();
            let disc = b * b - aa * (p.length_squared() - r * r);
            let t = (-b - disc.sqrt()) / aa;
            (disc > 0. && (0.0..=1.0).contains(&t)).then_some(t)
        };
        let t = root(m - h * u, d - dh * u)
            .filter(|t| (0.0..=len).contains(&(h + t * dh)))
            .or_else(|| root(m, d).filter(|t| h + t * dh <= 0.))
            .or_else(|| root(m - axis, d).filter(|t| h + t * dh >= len))?;
        let normal = (m + t * d - u * (h + t * dh).clamp(0., len)).normalize();
        Some(VfxGroundHit {
            position: (start + t * d - normal * f64::from(radius))
                .as_vec3()
                .to_array(),
            normal: normal.as_vec3().to_array(),
            fraction: t as f32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{particles, runtime::InstanceId, timeline::ground::SceneGround};
    use icexiv_avfx::*;
    use std::sync::Arc;

    #[test]
    fn fit_ground_uses_foreign_capsule_and_skips_own() {
        let world = Arc::new(SceneGround::default());
        let c = ActorCapsule {
            start: -Vec3::X,
            end: Vec3::X,
            radius: 0.5,
        };
        world.refresh([(None, Some((InstanceId(1), &[c][..])))].into_iter());
        let mut file = particles::tests::document();
        assert!(!file.uses_scene_collision());
        file.timelines[0].binder_index = 0;
        file.schedulers.push(Default::default());
        file.schedulers[0].items.push(AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: 0,
        });
        file.timelines[0].items[0].end_time = 30;
        file.emitters[0].particle_items[0].parent_influence_coord = 2;
        file.binders.push(AvfxBinder {
            life: 30,
            transform_scale: 255,
            vfx_scale_bias: 1.,
            properties_start: Some(AvfxBinderProperties {
                bind_target_point_type: 1,
                coord_update_frame: -1,
                ..Default::default()
            }),
            data: Some(AvfxBinderData {
                spring_strength: Some(file.emitters[0].create_count.clone()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(file.uses_scene_collision());
        for (owner, y) in [(1, 0.), (2, 0.5)] {
            let runtime = particles::ParticleEnvironment::default()
                .runtime(&file)
                .with_binder_object_snapshot(VfxBinderObjectSnapshot::IDENTITY)
                .unwrap()
                .with_binder_listener(VfxBinderListener::Action {
                    command_matrix: VfxBinderMatrix::IDENTITY,
                    caster_point: -1,
                    target_points: vec![],
                    collision: world.excluding(InstanceId(owner)),
                })
                .unwrap();
            let mut playback = VfxPlayback::new(runtime);
            playback.advance(0.).unwrap();
            assert_eq!(playback.fallback_reason(), None);
            let mut quads = vec![];
            playback.sample(&mut quads, &mut vec![]);
            assert_eq!(quads[0].position, [0., y, 0.]);
        }
    }

    #[test]
    fn capsule_sweep_handles_caps_sphere_and_exits() {
        let c = ActorCapsule {
            start: Vec3::ZERO,
            end: Vec3::Y,
            radius: 0.5,
        };
        let hit = c.sweep(Vec3::Y * 3., Vec3::ZERO, 0.25).unwrap();
        assert_eq!(hit.position, [0., 1.5, 0.]);
        assert_eq!(hit.fraction, 1.25 / 3.);
        assert_eq!(hit.normal, [0., 1., 0.]);
        assert!(c.sweep(Vec3::ZERO, Vec3::X, 0.).is_none());
        assert!(c.sweep(Vec3::X, Vec3::X, 0.).is_none());
        let sphere = ActorCapsule {
            end: Vec3::ZERO,
            ..c
        };
        assert_eq!(
            sphere.sweep(-Vec3::X, Vec3::X, 0.).unwrap().normal,
            [-1., 0., 0.]
        );
    }

    #[test]
    fn moving_capsule_reflects_particle_before_pcb_and_filters_owner() {
        let world = Arc::new(SceneGround::default());
        let owner = InstanceId(1);
        let wall: Arc<[[[f32; 3]; 3]]> =
            Arc::new([[[-1., -1., 0.1], [0., 1., 0.1], [1., -1., 0.1]]]);
        let place = |x| {
            let c = ActorCapsule {
                start: Vec3::new(x, -1., 0.125),
                end: Vec3::new(x, 1., 0.125),
                radius: 0.05,
            };
            world.refresh(
                [(Some((&wall, glam::Mat4::IDENTITY)), Some((owner, &[c][..])))].into_iter(),
            );
        };
        place(1.);
        assert_eq!(
            world.hit_segment([0.; 3], [0., 0., 1.]).unwrap().position[2],
            0.1
        );
        let mut file = particles::tests::document();
        file.particles[0].collision_type = 1;
        let emitter = &mut file.emitters[0];
        emitter.emitter_type = Some(EmitterType::ConeModel);
        let mut speed = emitter.create_count.clone();
        speed.keys[0].z = 0.125;
        let mut disabled = speed.clone();
        disabled.keys[0].z = 0.;
        disabled.random_type = 6;
        emitter.data = Some(AvfxEmitterData::ConeModel(ConeModelEmitterData {
            rotation: EmitterDataRotation {
                angles_random: std::array::from_fn(|_| disabled.clone()),
                ..Default::default()
            },
            generate_method: 1,
            divide_x: 1,
            divide_y: 1,
            injection_speed: speed,
            radius_random: disabled.clone(),
            injection_speed_random: disabled.clone(),
            injection_angle_random: disabled,
            ..Default::default()
        }));
        let runtime = particles::ParticleEnvironment::default()
            .runtime(&file)
            .with_binder_listener(VfxBinderListener::Action {
                command_matrix: VfxBinderMatrix::IDENTITY,
                caster_point: -1,
                target_points: vec![],
                collision: world.excluding(InstanceId(2)),
            })
            .unwrap();
        let mut playback = VfxPlayback::new(runtime);
        assert_eq!(playback.fallback_reason(), None);
        place(0.);
        assert_eq!(
            world
                .excluding(owner)
                .hit_segment([0.; 3], [0., 0., 1.])
                .unwrap()
                .position[2],
            0.1
        );
        assert_eq!(world.hit_y([0., 2., 0.125], -1.), Some(1.05));
        assert_eq!(world.excluding(owner).hit_y([0., 2., 0.125], -1.), None);
        for expected in [0.075, 0.0125, -0.1] {
            playback.advance(1. / 30.).unwrap();
            let mut quads = vec![];
            playback.sample(&mut quads, &mut vec![]);
            let z = quads[0].position[2];
            assert!((z - expected).abs() < 1e-6, "{z} != {expected}");
        }
    }
}
