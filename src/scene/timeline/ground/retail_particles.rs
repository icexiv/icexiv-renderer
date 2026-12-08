use super::*;
use crate::assets::{
    avfx::*,
    furniture::{FurnitureModelKind, collision::load_collision, furniture_sgb_path},
    resource::{Platform, SqPackResource},
    sqpack::read_entry,
};
use std::{fs::File, path::PathBuf, sync::Mutex};

#[derive(Debug)]
struct Measured {
    ground: Ground,
    calls: Mutex<Vec<([f32; 3], [f32; 3], Option<[f32; 3]>)>>,
}

impl VfxGroundRaycast for Measured {
    fn hit_y(&self, origin: [f32; 3], end_y: f32) -> Option<f32> {
        self.ground.hit_y(origin, end_y)
    }

    fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit> {
        let hit = self.ground.hit_segment(start, end);
        self.calls
            .lock()
            .unwrap()
            .push((start, end, hit.map(|h| h.position)));
        hit
    }
}

#[test]
#[ignore = "requires XIV_GAME_DIR, Win32 2026.11.03"]
fn retail_particles_query_furniture_collision_during_staged_updates() {
    let root = PathBuf::from(std::env::var_os("XIV_GAME_DIR").unwrap());
    let mut dat = File::open(root.join("sqpack/ffxiv/080000.win32.dat0")).unwrap();
    let mut game = SqPackResource::from_existing(&root);
    let mesh = load_collision(
        &mut game,
        &furniture_sgb_path(FurnitureModelKind::Indoor, 26),
        &mut vec![],
    )
    .unwrap();
    let targets = (0..=100)
        .map(|id| VfxBinderTargetSnapshot {
            id,
            matrix: VfxBinderMatrix::IDENTITY,
        })
        .collect::<Vec<_>>();
    let object = VfxBinderTargetObjectSnapshot {
        object: Some(VfxBinderObjectSnapshot::IDENTITY),
        targets: targets.clone(),
        vfx_scale: 1.,
    };
    for (key, offset) in [
        ("26b7dd5c73657651", 177035520),
        ("2965227f2288fdfc", 1792265856),
        ("43c354566314d82a", 862965376),
        ("4522ca83c243302e", 2898061312),
        ("9ba36eb46080f887", 475007360),
        ("be0e52e74b3985df", 2727838080),
        ("43c354566314d82a/controlled-reflection", 862965376),
        ("43c354566314d82a/controlled-prewarm", 862965376),
    ] {
        let bytes = read_entry(Platform::Win32, &mut dat, offset).unwrap();
        let mut file = AvfxFile::parse(&bytes).unwrap();
        let reflection_control = key.ends_with("/controlled-reflection");
        if key.ends_with("/controlled-prewarm") {
            let item = &mut file.emitters[2].particle_items[1];
            assert_eq!(item.target_index, 1);
            assert_eq!(file.particles[1].particle_type, Some(ParticleType::Quad));
            item.start_frame = 3;
            item.start_frame_null_update = true;
        }
        if reflection_control {
            assert_eq!(file.particles[1].collision_type, 0);
            file.particles[1].collision_type = 1;
        }
        let scene = Arc::new(SceneGround::default());
        // Use a floor and an upside-down copy to exercise descending and ascending rays.
        let floor = Mat4::from_translation(glam::vec3(0., -0.05, 0.));
        let floor = if reflection_control {
            floor * Mat4::from_rotation_z(0.35)
        } else {
            floor
        };
        let ceiling = Mat4::from_translation(glam::vec3(0., 0.60, 0.))
            * Mat4::from_rotation_x(std::f32::consts::PI);
        scene.update([(&mesh, floor), (&mesh, ceiling)].into_iter());
        let world = Arc::new(Measured {
            ground: Ground {
                triangles: vec![],
                scene: Some(scene),
            },
            calls: Default::default(),
        });
        let mut runtime = VfxRuntime::new(&file)
            .with_client_binder_random_state(
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
                VfxClientTrigMode::Sse2,
            )
            .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                empty_random_type: 0,
                empty_rgba: [1.; 4],
            })
            .with_client_particle_constructor()
            .with_binder_listener(VfxBinderListener::Action {
                command_matrix: VfxBinderMatrix::IDENTITY,
                caster_point: -1,
                target_points: vec![],
                collision: world.clone(),
            })
            .unwrap()
            .with_binder_object_snapshot(VfxBinderObjectSnapshot::IDENTITY)
            .unwrap()
            .with_binder_target_snapshot(&targets)
            .unwrap()
            .with_binder_target_objects(std::slice::from_ref(&object))
            .unwrap()
            .with_binder_camera_snapshot(VfxBinderCameraSnapshot {
                basis: VfxBinderMatrix::IDENTITY.basis,
                parallel_direction: [0., 0., 1.],
                position: [0., 2., 9.],
            })
            .unwrap();
        if file.binders.iter().any(|b| b.binder_type == 2) {
            runtime = runtime.with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
                empty_scalar_random_type: 0,
                vector_random_fallback: [0.; 3],
            });
        }
        let resolved = VfxDamageCircleSource::Resolved(Some(VfxBinderMatrix::IDENTITY));
        runtime = runtime.with_damage_circle_sources(Some(resolved.clone()), vec![Some(resolved)]);
        let mut playback = VfxPlayback::new(runtime);
        assert_eq!(playback.fallback_reason(), None, "{key}");
        let (mut quads, mut meshes) = (vec![], vec![]);
        let (mut rays, mut hits, mut first_hit, mut first_ray) = (0, 0, None, None);
        for frame in 0..120 {
            playback.advance(1. / 30.).unwrap();
            playback.sample(&mut quads, &mut meshes);
            for (a, b, hit) in world.calls.lock().unwrap().drain(..) {
                if reflection_control && rays == 1 {
                    assert_eq!(frame, 1);
                    assert!((a[1] + 0.022913378).abs() < 1e-6);
                    assert!(hit.is_none());
                }
                rays += 1;
                first_ray.get_or_insert((frame, a, b));
                if let Some(p) = hit {
                    hits += 1;
                    first_hit.get_or_insert((frame, p));
                }
            }
        }
        eprintln!("{key} rays={rays} hits={hits} firstRay={first_ray:?} firstHit={first_hit:?}");
        match key {
            "43c354566314d82a" | "43c354566314d82a/controlled-prewarm" => {
                // Coll 0 sweeps downward through the floor, then retires.
                assert_eq!((rays, hits), (1, 1));
                assert_eq!(first_hit.unwrap().0, 0);
                assert!((first_hit.unwrap().1[1] + 0.02446238).abs() < 1e-6);
            }
            "2965227f2288fdfc" => {
                // Coll 2 LightModels hit the underside on their upward sweeps.
                assert_eq!((rays, hits), (26, 26));
                assert_eq!(first_hit.unwrap().0, 0);
                assert!((first_hit.unwrap().1[1] - 0.5744624).abs() < 1e-6);
            }
            "4522ca83c243302e" => {
                assert_eq!((rays, hits), (1, 1));
                assert_eq!(first_hit.unwrap().0, 3);
            }
            "be0e52e74b3985df" => {
                assert_eq!((rays, hits), (1, 0));
                assert_eq!(first_ray.unwrap().0, 15);
            }
            "43c354566314d82a/controlled-reflection" => {
                assert_eq!((rays, hits), (20, 19));
                assert_eq!(first_hit.unwrap().0, 0);
                assert!((first_hit.unwrap().1[1] + 0.022913378).abs() < 1e-6);
            }
            _ => assert_eq!((rays, hits), (0, 0)),
        }
    }
}
