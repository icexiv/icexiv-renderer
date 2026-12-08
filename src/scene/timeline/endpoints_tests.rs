use super::*;
use crate::assets::{
    AvfxBinder, AvfxBinderData, AvfxBinderProperties, AvfxCurve, AvfxCurveKey, AvfxEmitter,
    AvfxEmitterItem, AvfxParticle, AvfxSchedulerItem, AvfxTimeline, AvfxTimelineItem, EmitterType,
    ParticleType, VfxCameraViewSnapshot,
};

const CASTER: BindTarget = BindTarget {
    origin: 1,
    kind: 0,
    id: -1,
};
const TARGET: BindTarget = BindTarget {
    origin: 2,
    kind: 0,
    id: -1,
};

fn binding(selector: BindTarget, object: f32, element: f32) -> Binding {
    Binding {
        logical_position: None,
        target: selector,
        position: [object, 0., 0.],
        quaternion: identity_quaternion(),
        scale: unit_scale(),
        elements: vec![Element {
            id: 4,
            basis: VfxBinderMatrix::IDENTITY.basis,
            position: [element, 0., 0.],
        }],
    }
}
fn curve(z: f32) -> AvfxCurve {
    AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.,
            y: 0.,
            z,
        }],
        ..Default::default()
    }
}
fn player() -> Result<ActionPlayer> {
    let cfg = Preview {
        visual_commands: vec![],
        controllers: vec![],
        units_per_second: 30.,
        action_end: None,
        loop_range: None,
        crossfade_clips: false,
        bindings: vec![binding(CASTER, 0., 1.), binding(TARGET, 2., 3.)],
        enabled_tracks: vec![],
        condition_inputs: None,
        command_frames: vec![],
        directional_goals: vec![],
        ground_triangles: vec![],
        simple_slot_captures: Default::default(),
    };
    let event = Event {
        chain: vec![Link {
            tmb: "point.tmb".into(),
            actor: 0,
            track: 0,
            command: 1,
            actor_start: 0,
            track_start: 0,
            start: 0,
            duration: 30,
            ability_delay: 0,
            conditions: None,
        }],
        avfx: "point.avfx".into(),
        targets: [CASTER, TARGET],
        scale: unit_scale(),
        rotation_radians: [0.; 3],
        position: [0.; 3],
        color: [1.; 4],
        visibility: 0,
    };
    let (mut p, _) = ActionPlayer::load(vec![event], cfg, |_| Ok(b"XFVA\0\0\0\0".to_vec()))?;
    // One Document: three staged timeline Point binders query the caster
    // ElementId, target object origin and target ElementId respectively.
    let mut file = AvfxFile {
        emitters: vec![AvfxEmitter {
            emitter_type: Some(EmitterType::Point),
            effector_index: -1,
            create_count: curve(1.),
            create_interval: curve(100.),
            particle_items: vec![AvfxEmitterItem {
                enabled: true,
                create_count: 1,
                create_probability: 100,
                parameter_link: -1,
                parent_influence_coord: 2,
                ..Default::default()
            }],
            ..Default::default()
        }],
        particles: vec![AvfxParticle {
            particle_type: Some(ParticleType::Quad),
            collision_type: -1,
            ..Default::default()
        }],
        schedulers: vec![Default::default()],
        ..Default::default()
    };
    // A First/Always color channel makes redundant inputs observable through
    // the client stream even if all three positions remain unchanged.
    file.particles[0].color.random[0] = Some(AvfxCurve {
        random_type: 4,
        ..curve(0.25)
    });
    for (i, (obj, point)) in [(0, 3), (1, 0), (1, 3)].into_iter().enumerate() {
        file.binders.push(AvfxBinder {
            binder_type: 0,
            bind_point_id: 4,
            life: 30,
            transform_scale: 255,
            following_target_orientation: true,
            vfx_scale_bias: 1.,
            properties_start: Some(AvfxBinderProperties {
                bind_point_type: obj,
                bind_target_point_type: point,
                bct: if point == 0 { -1 } else { 0 },
                bind_point_id: 4,
                coord_update_frame: -1,
                ..Default::default()
            }),
            data: Some(AvfxBinderData {
                spring_strength: Some(curve(1.)),
                ..Default::default()
            }),
            ..Default::default()
        });
        file.timelines.push(AvfxTimeline {
            binder_index: i as i32,
            items: vec![AvfxTimelineItem {
                enabled: true,
                start_time: 0,
                end_time: 30,
                binder_index: -1,
                effector_index: -1,
                emitter_index: 0,
                platform: 0,
                clip_index: -1,
            }],
            ..Default::default()
        });
        file.schedulers[0].items.push(AvfxSchedulerItem {
            enabled: true,
            start_time: 0,
            timeline_index: i as i32,
        });
    }
    p.assets[0].materials = crate::render::ParticleMaterials::prepare(&file);
    p.assets[0].file = file;
    Ok(p)
}
fn positions(p: &ActionPlayer) -> Vec<f32> {
    let mut positions: Vec<_> = p.sample().0.into_iter().map(|q| q.position[0]).collect();
    positions.sort_by(f32::total_cmp);
    positions
}
fn camera(x: f32) -> VfxCameraViewSnapshot {
    let inv = glam::Mat4::from_translation(glam::Vec3::new(x, 0., 2.));
    VfxCameraViewSnapshot::from_view_matrices(
        inv.inverse().to_cols_array(),
        inv.to_cols_array(),
        256,
    )
}

#[test]
fn newborn_target_uses_latest_complete_valid_binding() -> Result<()> {
    let mut p = player()?;
    p.set_target_binding(binding(TARGET, 9., 8.))?;
    p.set_target_binding(binding(TARGET, 6., 7.))?;
    let mut invalid = binding(TARGET, 100., 9.);
    invalid
        .elements
        .push(binding(TARGET, 100., 10.).elements.remove(0));
    assert!(p.set_target_binding(invalid).is_err());
    let mut invalid = binding(TARGET, 10., 9.);
    invalid.quaternion[0] = f32::NAN;
    assert!(p.set_target_binding(invalid).is_err());
    p.advance_to(0.)?;
    assert_eq!(positions(&p), [1., 6., 7.]);
    Ok(())
}

#[test]
fn fallback_accepts_target_replacement_without_recreating_document() -> Result<()> {
    let mut p = player()?;
    // Deliberately unsupported Binder forces the pin's continuous path;
    // its explicit staged-only advance_with_* method would reject this input.
    p.assets[0].file.binders[0].binder_type = 255;
    p.set_camera_view(camera(0.))?;
    p.advance_to(0.)?;
    let reason = p.live[0]
        .playback
        .fallback_reason()
        .expect("fixture takes fallback")
        .to_owned();
    p.set_target_binding(binding(TARGET, 7., 11.))?;
    p.advance_to(0.)?;
    assert_eq!(p.live[0].target.object.unwrap().position[0], 2.);
    p.set_camera_view(camera(1.))?;
    p.set_caster_elements(CASTER, binding(CASTER, 0., 5.).snapshot()?.targets)?;
    p.advance_to(1. / 30.)?;
    let live = &p.live[0];
    assert_eq!(live.age, 1. / 30.);
    assert_eq!(live.playback.fallback_reason(), Some(reason.as_str()));
    assert_eq!(live.target.object.unwrap().position[0], 7.);
    assert_eq!(live.target.targets[0].matrix.position[0], 11.);
    Ok(())
}

#[test]
fn staged_point_targets_defer_at_equal_age_and_refresh_both_providers_once() -> Result<()> {
    for with_view in [true, false] {
        let mut p = player()?;
        if with_view {
            p.set_camera_view(camera(0.))?;
        }
        p.advance_to(0.)?;
        assert_eq!(p.live[0].playback.fallback_reason(), None);
        let initial = positions(&p);
        assert_eq!(initial, [1., 2., 3.]);
        let rng = p.live[0].playback.client_binder_random_state();
        p.set_target_binding(binding(TARGET, 7., 11.))?;
        p.advance_to(0.)?;
        assert_eq!(positions(&p), initial);
        assert_eq!(p.live[0].playback.client_binder_random_state(), rng);
        let caster = binding(CASTER, 0., 5.).snapshot()?.targets;
        p.set_caster_elements(CASTER, caster.clone())?;
        if with_view {
            p.set_camera_view(camera(1.))?;
        }
        p.advance_to(1. / 30.)?;
        assert_eq!(p.live[0].playback.fallback_reason(), None);
        let moved = positions(&p);
        assert_eq!(moved, [5., 7., 11.]);
        let rng = p.live[0].playback.client_binder_random_state();
        assert!(rng.is_some());
        for _ in 0..2 {
            p.set_caster_elements(CASTER, caster.clone())?;
            p.set_target_binding(binding(TARGET, 7., 11.))?;
            if with_view {
                p.set_camera_view(camera(1.))?;
            }
            p.advance_to(1. / 30.)?;
            assert_eq!(positions(&p), moved);
            assert_eq!(p.live[0].playback.client_binder_random_state(), rng);
        }
    }
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn retail_scene_action(
    game: &mut crate::assets::resource::SqPackResource,
    path: &str,
    [x, height, z]: [f32; 3],
    triangles: Vec<[[f32; 3]; 3]>,
) -> Result<(ActionPlayer, DrawAssets)> {
    use crate::assets::resource::Resource;
    let event = serde_json::from_value(serde_json::json!({
        "chain": [{"tmb":"ground.tmb","actor":2,"track":0,"command":1,
            "actor_start":0,"track_start":0,"start":0,"duration":120,"ability_delay":0,"conditions":null}],
        "avfx":path, "scale":[1,1,1], "rotation_radians":[0,0,0], "position":[0,0,0],
        "color":[1,1,1,1],"visibility":0,"targets":[
            {"origin":1,"kind":0,"id":-1},{"origin":2,"kind":0,"id":-1}]
    }))?;
    let mut config: Preview = serde_json::from_value(serde_json::json!({
        "units_per_second":30, "bindings":[
            {"target":{"origin":1,"kind":0,"id":-1},"position":[x,height,z]},
            {"target":{"origin":2,"kind":0,"id":-1},"position":[0,0,0]}]
    }))?;
    config.ground_triangles = triangles;
    ActionPlayer::load(vec![event], config, |path| Ok(game.read(path)?))
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
fn retail_fit_ground_action_matches_the_same_scene_with_a_projected_host() -> Result<()> {
    use crate::assets::resource::{Resource, SqPackResource};
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let path = "vfx/monster/m0159/eff/m0159sp_03t0s.avfx";
    let source = game.read(path)?;
    let file = AvfxFile::parse(&source).map_err(anyhow::Error::msg)?;
    assert!(
        file.binders
            .iter()
            .any(|b| b.properties_start.as_ref().is_some_and(|p| {
                b.binder_type == 0 && p.bind_point_type == 0 && p.bind_target_point_type == 1
            }))
    );
    let mut sample = |height: f32, collision: bool| -> Result<Vec<[f32; 3]>> {
        let triangles = if collision {
            vec![
                [[0., 2., 0.], [4., 6., 0.], [0., 2., 4.]],
                [[0., 0., 0.], [4., 0., 0.], [0., 0., 4.]],
            ]
        } else {
            vec![]
        };
        let (mut p, draw) = retail_scene_action(&mut game, path, [1., height, 1.], triangles)?;
        assert!(draw.textures.iter().all(Option::is_some));
        let mut result = vec![];
        for frame in 0..30 {
            p.advance_to(f64::from(frame) / 30.)?;
            assert_eq!(p.live[0].playback.fallback_reason(), None);
            let (quads, models) = p.sample();
            result.extend(quads.iter().map(|q| q.position));
            result.extend(models.iter().map(|m| m.position));
        }
        Ok(result)
    };
    let ground = sample(6., true)?;
    assert!(!ground.is_empty());
    assert_eq!(ground, sample(3., false)?);
    let clear = sample(6., false)?;
    assert!(
        ground
            .iter()
            .zip(&clear)
            .any(|(hit, miss)| (miss[1] - hit[1] - 3.).abs() < 1e-4)
    );
    Ok(())
}

#[test]
fn fit_ground_refreshed_caster_and_target_follow_nearest_collision_at_their_own_positions()
-> Result<()> {
    let mut p = player()?;
    let file = &mut p.assets[0].file;
    // Retain the first two Point timelines, which already follow a caster and target.
    file.schedulers[0].items.truncate(2);
    for binder in &mut file.binders[..2] {
        binder
            .properties_start
            .as_mut()
            .unwrap()
            .bind_target_point_type = 1;
    }
    p.ground = Arc::new(ground::Ground::new(vec![
        [[0., 2., 0.], [8., 10., 0.], [0., 2., 8.]],
        [[0., 0., 0.], [8., 0., 0.], [0., 0., 8.]],
    ])?);
    let frame =
        |p: &mut ActionPlayer, time, caster_x: f32, target_x: f32| -> Result<Vec<[f32; 3]>> {
            for (selector, x) in [(CASTER, caster_x), (TARGET, target_x)] {
                p.set_scene_endpoint(
                    selector,
                    glam::Mat4::from_translation(glam::vec3(x, 6., 1.)),
                    vec![],
                )?;
            }
            p.advance_to(time)?;
            assert_eq!(p.live[0].playback.fallback_reason(), None);
            let mut out: Vec<_> = p.sample().0.into_iter().map(|q| q.position).collect();
            out.sort_by(|a, b| a[0].total_cmp(&b[0]));
            Ok(out)
        };
    assert_eq!(frame(&mut p, 0., 1., 3.)?, [[1., 3., 1.], [3., 5., 1.]]);
    assert_eq!(
        frame(&mut p, 1. / 30., 2., 4.)?,
        [[2., 4., 1.], [4., 6., 1.]]
    );
    assert_eq!(
        frame(&mut p, 2. / 30., 3., 12.)?,
        [[3., 5., 1.], [12., 6., 1.]]
    );
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires XIV_GAME_DIR"]
fn retail_territories_feed_terrain_chunks_and_placed_lgb_meshes_to_c012() -> Result<()> {
    use crate::{assets::{Assets, SqPackResource}, scene::{EntitySpec, Scene}};
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let assets = Assets::new();
    let mut scene = Scene::new();
    let owner = scene.add_entity(EntitySpec::default())?;
    // Nearest hits from the installed client's MeshPCB Intersect on the authored mesh bytes.
    let queries = [
        (132, [
            ([-76.4204508, -23.7501647, 301.1749980], -26.0001682), // tr1420.pcb
            ([32.2409991, -15.8500229, 109.2733063], -18.1000229), // f1t0_ia1_dsk2.pcb
            ([533.3333333, -51.6625099, 85.3333333], -53.9125099), // tr2417.pcb
            ([-20.7936622, 0.8543155, 42.8991965], -1.3956850), // f1t0_if1_obji.pcb
            ([49.8225366, -30.6819592, 789.7787882], -32.9319601), // tr1628.pcb
            ([7.4358228, -18.8496974, 129.9207456], -21.0996974), // f1t0_b0_fnc1.pcb
            ([644.5596924, 6.2485975, 292.6374613], 3.9985953), // tr2620.pcb
            ([205.5753340, 3.4959962, 31.1408992], 1.2459962), // f1t0_ie2_fnt21.pcb
            ([594.0934652, -30.7130356, -40.4322632], -32.9630401), // tr2515.pcb
            ([-99.1084915, 10.7717206, 9.3790970], 8.5217205), // f1t0_p0_rocke.pcb
            ([405.3333333, -51.6625099, 85.3333333], -53.9125099), // tr2217.pcb
            ([-71.2353034, 3.9500000, -11.7525956], 1.7000003), // f1t0_ie0_fnt2.pcb
        ]),
        (128, [
            ([10.6666667, 2.2500000, -106.6666667], 0.0000000), // tr1614.pcb
            ([-9.0297948, 94.2500002, 17.8707101], 92.0000002), // s1t0_id1_gmc7.pcb
            ([48.5112470, 46.6033312, 118.0534592], 44.5731765), // tr1617.pcb
            ([-8.8642829, 54.2849960, 45.1617570], 52.0349960), // s1t0_b0_bwg1.pcb
            ([149.3331706, 2.2500000, 277.3333333], 0.0000000), // tr1820.pcb
            ([-7.4260158, 46.3018404, -55.1916824], 44.0518404), // s1t0_b0_bwg5.pcb
            ([149.3331706, 2.2500000, 245.3331706], 0.0000000), // tr1819.pcb
            ([-39.2613069, 44.7698029, 202.6869416], 42.5198029), // s1t0_if0_twn1.pcb
            ([74.6666667, 2.2500000, -266.6666667], 0.0000000), // tr1711.pcb
            ([-3.1651469, 43.6650053, -159.2591544], 41.4150056), // s1t0_is1_wat1.pcb
            ([-86.8195546, 37.7500000, 109.3514201], 35.5000000), // tr1417.pcb
            ([-44.4158231, 6.3243754, 166.3652954], 4.0743756), // s1t0_a0_tal1.pcb
        ]),
        (130, [
            ([158.4214071, 6.3499947, -8.1737812], 4.2099998), // tr1815.pcb
            ([16.0557723, 9.9499884, -99.5734164], 7.6999884), // w1t0_ia1_chr1.pcb
            ([125.1715450, 6.3500071, 41.9001615], 4.1000071), // tr1716.pcb
            ([41.5670507, 7.0773652, -126.8075260], 4.8273652), // w1t0_p0_plt1.pcb
            ([128.0650267, 2.2506690, -130.6512909], 0.0006695), // tr1813.pcb
            ([131.0650318, 7.6088144, -70.6843335], 5.3588144), // w1t0_w0_bod5b.pcb
            ([52.4130135, 12.2500947, -7.1140493], 10.0000950), // tr1615.pcb
            ([84.8380999, 40.9463587, -18.3214299], 38.6963587), // w1t0_f0_pol1.pcb
            ([-10.3154631, 95.3690643, -0.1965768], 93.1190641), // tr1515.pcb
            ([-144.8364225, 6.8100001, -110.4480659], 4.5600001), // w1t0_w0_stp1.pcb
            ([-131.5812073, 7.7466149, 98.1216304], 5.6641176), // tr1317.pcb
            ([-115.5282154, 68.5011942, 39.9239550], 66.2511940), // w1t0_f0_twr3.pcb
        ]),
    ];
    for (id, rays) in queries {
        scene.set_territory(id,&mut game)?;
        for (origin, expected) in rays {
            let height = scene.ground_hit(origin,[origin[0],origin[1]-11.,origin[2]]).map(|h| h.position[1]).context("missing terrain hit")?;
            assert!((height - expected).abs() < 0.0002, "territory {id} at {origin:?}: {height} vs {expected}");
        }
        assert!(scene.ground_hit([9000.,100.,9000.],[9000.,89.,9000.]).is_none());
    }
    assert!(scene.set_territory(u32::MAX, &mut game).is_err());
    let [x,y,z] = queries[2].1[1].0;
    let height = queries[2].1[1].1;
    let sample = |scene: &mut Scene, game: &mut SqPackResource, host_height: f32| -> Result<Vec<[f32;3]>> {
        let (action, draw) = retail_scene_action(game, "vfx/monster/m0159/eff/m0159sp_03t0s.avfx",
            [x,host_height,z],vec![])?;
        scene.play_action(owner, action,draw)?;
        let mut results = Vec::new();
        for frame in 0..30 {
            scene.seek_action(&assets, owner, f64::from(frame)/30.)?;
            let p = scene.action(owner).unwrap();
            assert_eq!(p.live[0].playback.fallback_reason(), None);
            let (quads, models) = p.sample();
            results.extend(quads.iter().map(|q| q.position));
            results.extend(models.iter().map(|m| m.position));
        }
        assert!(!results.is_empty());
        Ok(results)
    };
    let hit = sample(&mut scene,&mut game,y-1.)?;
    scene.clear_territory();
    let projected = sample(&mut scene,&mut game,height)?;
    let miss = sample(&mut scene,&mut game,y-1.)?;
    assert_eq!(hit.len(),projected.len());
    for (placed,reference) in hit.iter().zip(&projected) {
        assert!((glam::Vec3::from(*placed)-glam::Vec3::from(*reference)).length() < 0.0002);
    }
    assert!(miss.iter().zip(&hit).any(|(a,b)| (a[1]-b[1]).abs() > 0.5));
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires XIV_GAME_DIR"]
fn retail_furniture_provides_live_collision_to_scene_and_entity_actions() -> Result<()> {
    use crate::{assets::{Assets, SqPackResource}, scene::{Scene, EntitySpec, standalone::StandaloneSpec}};
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let caster = scene.add_entity(EntitySpec::default())?;
    let furniture = |model_key| StandaloneSpec::Furniture { furniture_kind: "indoor".into(), model_key };
    let chair = scene.spawn(&mut assets, EntitySpec::default(), furniture(26).load(&mut game, None)?)?;
    let ray = |s: &Scene, x, z| s.ground_hit([x,2.,z],[x,-9.,z]).map(|h| h.position[1]);
    // Nonplanar surface in a child PCB node containing raw and quantized vertices.
    assert!((ray(&scene, 0.05, 0.1).unwrap() - 0.025033474).abs() < 2e-6);
    assert!((ray(&scene, 0.3, 0.2).unwrap() - 0.022693396).abs() < 2e-6);
    scene.remove_entity(chair)?;
    assert_eq!(ray(&scene, 0.05, 0.1), None);
    let transform = |x, y| glam::Mat4::from_translation(glam::vec3(x, y, 0.));
    let table = scene.spawn(&mut assets, EntitySpec {
        name: Some("table".into()), transform: transform(4.,1.), ..Default::default()
    }, furniture(1).load(&mut game, None)?)?;
    scene.advance(&assets, 0.)?;
    assert_eq!(ray(&scene, 0.3, 0.2), None);
    let expected = 1.80041695;
    assert!((ray(&scene, 4.3, 0.2).unwrap() - expected).abs() < 2e-6);

    let checkpoints = |scene: &mut Scene,
                       game: &mut SqPackResource,
                       entity: bool,
                       y|
     -> Result<Vec<[f32; 3]>> {
        let (action, draw) = retail_scene_action(
            game,
            "vfx/monster/m0159/eff/m0159sp_03t0s.avfx",
            [4.3, y, 0.2],
            vec![],
        )?;
        let owner = if entity { table } else { caster };
        scene.play_action(owner, action, draw)?;
        let mut result = Vec::new();
        for frame in 0..30 {
            let t = f64::from(frame) / 30.;
            scene.seek_action(&assets, owner, t)?;
            let p = scene.action(owner).unwrap();
            assert_eq!(p.live[0].playback.fallback_reason(), None);
            let (quads, models) = p.sample();
            result.extend(quads.iter().map(|q| q.position));
            result.extend(models.iter().map(|m| m.position));
        }
        assert!(!result.is_empty());
        Ok(result)
    };
    let hit = checkpoints(&mut scene, &mut game, false, 4.)?;
    let on_entity = checkpoints(&mut scene, &mut game, true, 4.)?;
    assert_eq!(hit, on_entity);
    scene.set_transform(table, transform(-4., 1.))?;
    scene.advance(&assets, 0.)?;
    assert_eq!(ray(&scene, 4.3, 0.2), None);
    let projected = checkpoints(&mut scene, &mut game, false, expected)?;
    for (a, b) in hit.iter().zip(&projected) {
        assert!((glam::Vec3::from(*a) - glam::Vec3::from(*b)).length() < 3e-6);
    }
    let miss = checkpoints(&mut scene, &mut game, false, 4.)?;
    assert!(
        hit.iter()
            .zip(miss)
            .any(|(hit, miss)| (miss[1] - hit[1] - (4. - expected)).abs() < 2e-5)
    );
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original Stone AVFX and textures in XIV_GAME_DIR"]
fn retail_stone_follows_the_posed_target_like_native_directional_queries() -> Result<()> {
    use crate::assets::{
        VfxDamageCircleBox, VfxDamageCircleGeometry,
        resource::{Resource, SqPackResource},
    };
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let event = serde_json::json!({
        "chain":[{"tmb":"chara/action/magic/cnj_white/stone.tmb","actor":2,"track":6,"command":13,
            "actor_start":0,"track_start":0,"start":2,"duration":30,"ability_delay":0,"conditions":null}],
        "avfx":"vfx/action/mgc_stone1/eff/mgc_ston1t0h.avfx",
        "targets":[{"origin":1,"kind":0,"id":-1},{"origin":2,"kind":0,"id":-1}],
        "scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0],"color":[1,1,1,1],"visibility":0
    });
    // Both references and their output matrices are captured from the action
    // listener and the original CharacterBase/Model routines for these boxes.
    let frame = |side: bool| {
        let (basis, position) = if side {
            (
                [
                    [0.3713907, 0., 0.9284767],
                    [0., 1., 0.],
                    [-0.9284767, 0., 0.3713907],
                ],
                [-1., 0.8484849, 0.20000005],
            )
        } else {
            (
                [
                    [0.91649085, 0., -0.4000557],
                    [0., 1.0000001, 0.],
                    [0.4000557, 0., 0.91649085],
                ],
                [0.81746054, 1.2063493, 1.],
            )
        };
        DirectionalGoalFrame {
            occurrence: 0,
            binder: 0,
            ordinal: 0,
            result: DirectionalQuery::Matrix { basis, position },
        }
    };
    let mut make = |use_model: bool| -> Result<ActionPlayer> {
        let mut cfg =
            serde_json::from_str::<Preview>(include_str!("../../../examples/stone-preview.json"))?;
        cfg.bindings[0].position = [3., 2., 6.];
        cfg.bindings[3].position = [0.; 3];
        cfg.bindings[0].elements = vec![Element {
            id: 16,
            position: [0., 0.9, 1.],
            basis: VfxBinderMatrix::IDENTITY.basis,
        }];
        if !use_model {
            cfg.directional_goals = vec![frame(false)];
        }
        let (mut p, _) =
            ActionPlayer::load(vec![serde_json::from_value(event.clone())?], cfg, |path| {
                Ok(game.read(path)?)
            })?;
        if use_model {
            p.set_damage_circle_model(
                TARGET,
                Some(VfxDamageCircleModel {
                    center: [0.25, 1., -0.3],
                    rotation: [0., 0., 0., 1.],
                    bounds: VfxDamageCircleGeometry::BoneBoxes(vec![
                        VfxDamageCircleBox {
                            min: [-1., 0., -1.],
                            max: [1., 2., 1.],
                            transform: VfxBinderMatrix::IDENTITY,
                        },
                        VfxDamageCircleBox {
                            min: [-1., -0.5, -0.5],
                            max: [0.5, 1., 0.5],
                            transform: VfxBinderMatrix {
                                basis: [[-1., 0.2, 0.], [0., 2., 0.], [0.1, 0., 1.]],
                                position: [0.75, 1., -0.5],
                            },
                        },
                    ]),
                }),
            )?;
        }
        Ok(p)
    };
    let mut model = make(true)?;
    let mut native = make(false)?;
    let mut fixed = make(false)?;
    let mut count = 0;
    let mut moved = false;
    let packets = |p: &ActionPlayer| {
        let (q, m) = p.sample();
        q.iter()
            .map(|q| q.position)
            .chain(m.iter().map(|m| m.position))
            .collect::<Vec<_>>()
    };
    for tick in 0..60 {
        if tick == 18 {
            let m = glam::Mat4::from_translation(glam::vec3(-8., 0., 3.));
            for p in [&mut model, &mut native, &mut fixed] {
                p.set_scene_endpoint(
                    CASTER,
                    m,
                    vec![VfxBinderTargetSnapshot {
                        id: 16,
                        matrix: VfxBinderMatrix {
                            position: [0., 0.9, 1.],
                            ..VfxBinderMatrix::IDENTITY
                        },
                    }],
                )?;
            }
            native.set_directional_goal(frame(true))?;
        }
        for p in [&mut model, &mut native, &mut fixed] {
            p.advance_to(f64::from(tick) / 60.)?;
            assert!(
                p.live
                    .iter()
                    .all(|l| l.playback.fallback_reason().is_none()),
                "{:?}",
                p.diagnostics
            );
        }
        let (a, b) = (packets(&model), packets(&native));
        assert_eq!(a.len(), b.len(), "tick {tick}");
        count += a.len();
        for (observed, expected) in a.iter().flatten().zip(b.iter().flatten()) {
            assert!(
                (observed - expected).abs() < 0.0002,
                "tick {tick}: {observed} vs {expected}"
            );
        }
        moved |= tick >= 18 && b != packets(&fixed);
    }
    assert!(
        count > 0 && moved,
        "expected a live Stone projectile to follow the new reference"
    );
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
fn retail_camera_binder_reads_empty_distance_under_the_scene_inverse_view() -> Result<()> {
    use crate::assets::resource::{Resource, SqPackResource};
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let path = "vfx/monster/gimmick/eff/crystal_dorazonb_yamigt_t0m.avfx";
    let file = AvfxFile::parse(&game.read(path)?).map_err(anyhow::Error::msg)?;
    assert!(file.binders.iter().any(|b| {
        b.binder_type == 3
            && b.data
                .as_ref()
                .is_some_and(|d| d.distance.is_none() && d.distance_random.is_none())
    }));
    let (mut p, draw) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
    assert!(draw.textures.iter().all(Option::is_some));
    let mut counts = [0; 2];
    for frame in 0..90 {
        let mut view = camera(1.);
        view.inverse_view.position = [(frame as f32) * 0.01, 2., 9.];
        p.set_camera_view(view)?;
        p.advance_to(f64::from(frame) / 30.)?;
        assert!(
            p.live
                .iter()
                .all(|l| l.playback.fallback_reason().is_none())
        );
        counts[0] += p.live.len();
        let (quads, models) = p.sample();
        counts[1] += quads.len() + models.len();
    }
    assert!(counts[0] > 0 && counts[1] > 0, "{counts:?}");
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
fn retail_linear_and_point_binders_in_c012() -> Result<()> {
    use crate::assets::resource::{Resource, SqPackResource};
    use icexiv_avfx::AvfxBinder;

    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let samples: [(&str, fn(&AvfxBinder) -> bool); 8] = [
        ("vfx/monster/c0601/eff/c0601sp_06t0s.avfx", |b| {
            b.binder_type == 0
                && b.properties_start.as_ref().is_some_and(|p| {
                    p.bind_point_type == 1 && p.bind_point_id == 29 && p.position.random_x.is_some()
                })
        }),
        ("vfx/action/ab_swd_abl025/eff/ab_swd025_c0p.avfx", |b| {
            b.properties_start
                .as_ref()
                .is_some_and(|p| p.bind_point_id == 16 && p.binder_name == "n_root")
        }),
        ("vfx/monster/c1101/eff/c1101_hide_sp12_c0x.avfx", |b| {
            b.binder_type == 1 && b.adjust_to_screen_enabled
        }),
        ("vfx/monster/m0354/eff/m0354sp02c0c.avfx", |b| {
            b.binder_type == 1
                && b.data
                    .as_ref()
                    .is_some_and(|d| d.carry_over_factor.is_none())
        }),
        ("vfx/monster/m0458/eff/m0458sp_01c0t.avfx", |b| {
            b.binder_type == 1
                && [&b.properties_start, &b.properties_goal]
                    .into_iter()
                    .flatten()
                    .any(|p| {
                        [
                            &p.position.random_x,
                            &p.position.random_y,
                            &p.position.random_z,
                        ]
                        .into_iter()
                        .any(Option::is_some)
                    })
        }),
        ("vfx/monster/m0656/eff/m0656sp_10_c0x.avfx", |b| {
            b.binder_type == 0 && b.adjust_to_screen_enabled && b.following_target_orientation
        }),
        ("vfx/monster/m0539/eff/m0539sp03c0w.avfx", |b| {
            b.binder_type == 0
                && b.following_target_orientation
                && b.start_to_global_direction
                && b.properties_start.as_ref().is_some_and(|p| {
                    p.bind_target_point_type == 3 && p.bind_point_id == 17
                })
        }),
        ("vfx/monster/m7001/eff/m7001sp_09t0h.avfx", |b| {
            b.binder_type == 0 && b.rotation_type == 4
        }),
    ];
    for (path, predicate) in samples {
        let file = AvfxFile::parse(&game.read(path)?).map_err(anyhow::Error::msg)?;
        assert!(file.binders.iter().any(predicate), "{path}");
        let (mut p, draw) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        assert!(draw.textures.iter().all(Option::is_some));
        let elements = (0..=100)
            .map(|id| VfxBinderTargetSnapshot {
                id,
                matrix: VfxBinderMatrix::IDENTITY,
            })
            .collect::<Vec<_>>();
        p.set_scene_endpoint(CASTER, glam::Mat4::IDENTITY, elements.clone())?;
        p.set_scene_endpoint(
            TARGET,
            glam::Mat4::from_translation(glam::vec3(3., 1., 5.)),
            elements,
        )?;
        p.set_camera_view(camera(1.))?;
        let mut count = 0;
        for frame in 0..90 {
            p.advance_to(f64::from(frame) / 30.)?;
            assert!(
                p.live
                    .iter()
                    .all(|l| l.playback.fallback_reason().is_none()),
                "{path}: {:?}",
                p.diagnostics
            );
            let (q, m) = p.sample();
            count += q.len() + m.len();
        }
        assert!(count > 0, "{path}");
    }
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
fn retail_on_vertex_injection_direction_in_c012() -> Result<()> {
    use crate::assets::resource::SqPackResource;

    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let samples = [
        (
            "vfx/monster/m0347/eff/m0347_show002_c0m1.avfx",
            4,
            EmitterType::Model,
            true,
        ),
        (
            "vfx/rrp/2km_ws_s16/eff/2km_ws16_c2x.avfx",
            6,
            EmitterType::Model,
            false,
        ),
        (
            "vfx/common/eff/m0563_cbbm_ded_c0e1.avfx",
            7,
            EmitterType::SphereModel,
            false,
        ),
    ];
    for (path, index, kind, has_speed) in samples {
        let (mut original, draw) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        let (mut mirrored, _) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        assert!(draw.textures.iter().all(Option::is_some), "{path}");
        let emitter = &mut mirrored.assets[0].file.emitters[index];
        assert_eq!(emitter.emitter_type, Some(kind));
        assert!(emitter.any_direction && emitter.injection_angle_random[0].keys[0].z > 0.);
        // Preserve the original curve mode and shared stream order. Only the
        // authored angle amplitude changes sign in the comparison scene.
        for key in &mut emitter.injection_angle_random[0].keys {
            key.z = -key.z;
        }
        for p in [&mut original, &mut mirrored] {
            let points = (0..=100)
                .map(|id| VfxBinderTargetSnapshot {
                    id,
                    matrix: VfxBinderMatrix::IDENTITY,
                })
                .collect::<Vec<_>>();
            p.set_scene_endpoint(CASTER, glam::Mat4::IDENTITY, points.clone())?;
            p.set_scene_endpoint(TARGET, glam::Mat4::IDENTITY, points)?;
            p.set_camera_view(camera(1.))?;
        }
        let mut count = 0;
        let mut moved = false;
        for frame in 0..90 {
            let mut samples = Vec::with_capacity(2);
            for p in [&mut original, &mut mirrored] {
                p.advance_to(f64::from(frame) / 30.)?;
                assert!(
                    p.live
                        .iter()
                        .all(|l| l.playback.fallback_reason().is_none()),
                    "{path}: {:?}",
                    p.diagnostics
                );
                let (q, m) = p.sample();
                let positions = q
                    .iter()
                    .map(|q| q.position)
                    .chain(m.iter().map(|m| m.position))
                    .collect::<Vec<_>>();
                assert!(positions.iter().flatten().all(|v| v.is_finite()));
                samples.push(positions);
            }
            assert_eq!(samples[0].len(), samples[1].len(), "{path}");
            count += samples[0].len();
            moved |= samples[0] != samples[1];
        }
        assert!(
            count > 0 && (!has_speed || moved),
            "{path}: {count}, moved={moved}"
        );
    }
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
fn retail_child_emitter_vr_in_c012() -> Result<()> {
    use crate::assets::resource::SqPackResource;

    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    for (path, injected) in [
        ("vfx/monster/gimmick3/eff/n4r2_b2_g03t0k1.avfx", false),
        ("vfx/monster/m0664/eff/m0664sp_04c0d1.avfx", false),
        ("vfx/action/ab_2ast030/eff/ab_2gl030_c0p.avfx", false),
        ("vfx/common/eff/ab_2bw018_stlp_c0p.avfx", false),
        ("vfx/mks/2gn_ws_s26/eff/wgn_ws26_c0k1.avfx", false),
        ("vfx/monster/m0071/eff/m0071_sp020_c1r1.avfx", false),
        ("vfx/action/ab_2ast030/eff/ab_2gl030_c0p.avfx", true),
    ] {
        let (mut recorded, draw) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        assert!(draw.textures.iter().all(Option::is_some), "{path}");
        let (mut mirrored, _) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        if injected {
            // This fixture changes only the retail parent's empty IjS curve.
            // It retains the real CylinderModel, child graph, materials and textures.
            for player in [&mut recorded, &mut mirrored] {
                let file = &mut player.assets[0].file;
                let mut speed = file.emitters[5].rotation_velocity[0].clone();
                speed.keys[0].z = 0.125;
                let Some(icexiv_avfx::AvfxEmitterData::CylinderModel(data)) =
                    &mut file.emitters[4].data
                else {
                    panic!("expected the authored CylinderModel parent")
                };
                assert!(data.injection_speed.keys.is_empty());
                data.injection_speed = speed;
            }
        }
        for emitter in &mut mirrored.assets[0].file.emitters {
            for curve in &mut emitter.rotation_velocity {
                for key in &mut curve.keys {
                    key.x = -key.x;
                    key.y = -key.y;
                    key.z = -key.z;
                }
            }
        }
        let mut peak = 0;
        let mut moved = false;
        for p in [&mut recorded, &mut mirrored] {
            let elements = (0..=100)
                .map(|id| VfxBinderTargetSnapshot {
                    id,
                    matrix: VfxBinderMatrix::IDENTITY,
                })
                .collect::<Vec<_>>();
            p.set_scene_endpoint(CASTER, glam::Mat4::IDENTITY, elements.clone())?;
            p.set_scene_endpoint(
                TARGET,
                glam::Mat4::from_translation(glam::vec3(3., 1., 5.)),
                elements,
            )?;
            for host in [CASTER, TARGET] {
                p.set_damage_circle_model(
                    host,
                    Some(VfxDamageCircleModel {
                        center: [0., 1., 0.],
                        rotation: [0., 0., 0., 1.],
                        bounds: crate::assets::VfxDamageCircleGeometry::BoneBoxes(vec![
                            crate::assets::VfxDamageCircleBox {
                                min: [-0.5, 0., -0.5],
                                max: [0.5, 2., 0.5],
                                transform: VfxBinderMatrix::IDENTITY,
                            },
                        ]),
                    }),
                )?;
            }
            p.set_camera_view(camera(1.))?;
        }
        for frame in 0..90 {
            let mut geometry = Vec::with_capacity(2);
            for p in [&mut recorded, &mut mirrored] {
                p.advance_to(f64::from(frame) / 30.)?;
                assert!(
                    p.live
                        .iter()
                        .all(|l| l.playback.fallback_reason().is_none()),
                    "{path}: {:?}",
                    p.diagnostics
                );
                let (quads, models) = p.sample();
                let positions = quads
                    .iter()
                    .map(|q| q.position)
                    .chain(models.iter().map(|m| m.position))
                    .collect::<Vec<_>>();
                assert!(positions.iter().flatten().all(|v| v.is_finite()), "{path}");
                geometry.push(positions);
            }
            assert_eq!(geometry[0].len(), geometry[1].len(), "{path}");
            peak = peak.max(geometry[0].len());
            moved |= geometry[0] != geometry[1];
        }
        assert_eq!(moved, injected, "{path} injected={injected}");
        assert!(peak > 0, "{path}");
    }
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
fn retail_movement_powder_tracks_the_c012_host_across_spatial_intervals() -> Result<()> {
    use crate::assets::resource::SqPackResource;
    use icexiv_avfx::AvfxParticleData;

    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let path = "vfx/cut/chrhdb/chrhdb94120/eff/chrhdb94120_10a.avfx";
    let (mut moving, draw) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
    let (mut stationary, _) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
    assert!(
        moving.assets[0]
            .file
            .warnings
            .iter()
            .all(|w| !w.contains("Bind[1]: BnVr=3"))
    );
    let p = &moving.assets[0].file.particles[13];
    assert!(matches!(
        p.data,
        AvfxParticleData::Powder {
            use_character_movement: true,
            use_character_location: false,
            ..
        }
    ));
    assert_eq!(p.simple.as_ref().unwrap().create_interval_on_movement, 1.);
    assert!(draw.textures.iter().all(Option::is_some));
    let mut peak = [0; 2];
    let mut diverged = false;
    for frame in 0..100 {
        let mut positions = Vec::new();
        for (index, player) in [&mut stationary, &mut moving].into_iter().enumerate() {
            let offset = if index == 1 { frame as f32 * 0.8 } else { 0.0 };
            let position = [1. + offset, 2., 3.];
            let matrix = VfxBinderMatrix {
                position,
                ..VfxBinderMatrix::IDENTITY
            };
            player.set_scene_endpoint(
                CASTER,
                glam::Mat4::from_translation(position.into()),
                vec![VfxBinderTargetSnapshot { id: 29, matrix }],
            )?;
            player.set_camera_view(camera(1.))?;
            player.advance_to(f64::from(frame) / 30.)?;
            assert!(
                player
                    .live
                    .iter()
                    .all(|l| l.playback.fallback_reason().is_none()),
                "{frame}: {:?}",
                player
                    .live
                    .iter()
                    .map(|l| l.playback.fallback_reason())
                    .collect::<Vec<_>>()
            );
            let (quads, _) = player.sample();
            let pts: Vec<_> = quads
                .into_iter()
                .filter(|q| q.particle_index == 13)
                .map(|q| q.position)
                .collect();
            assert!(pts.iter().flatten().all(|v| v.is_finite()));
            peak[index] = peak[index].max(pts.len());
            positions.push(pts);
        }
        diverged |= positions[0] != positions[1];
    }
    assert_eq!(peak[0], 0);
    assert!(diverged && peak[1] > 0, "static and moving peaks {peak:?}");
    eprintln!("retail bMV stationary/moving peak {peak:?}");
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires the original game SqPack in XIV_GAME_DIR"]
fn retail_ipbv_quad_and_channeling_polyline_in_c012() -> Result<()> {
    use crate::assets::resource::SqPackResource;

    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    for (path, emitter, particle) in [
        ("vfx/monster/m0539/eff/m0539sp002c0h1.avfx", 3, 3),
        ("vfx/monster/m0539/eff/m0539sp03c0w.avfx", 3, 3),
        ("vfx/channeling/eff/chn_m0459_fire02k1.avfx", 0, 0),
        ("vfx/channeling/eff/chn_m0459_fire03k1.avfx", 0, 0),
        ("vfx/channeling/eff/chn_m0459_fire04k1.avfx", 0, 0),
    ] {
        let (mut original, draw) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        let (mut control, _) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        assert!(draw.textures.iter().all(Option::is_some), "{path}");
        let item = &mut control.assets[0].file.emitters[emitter].particle_items[0];
        assert!(item.inherit_parent_velocity);
        assert_eq!(item.target_index as usize, particle);
        item.inherit_parent_velocity = false;
        let mut compared = 0;
        let mut peak_delta = 0.0_f32;
        for frame in 0..90 {
            let mut samples = Vec::new();
            for p in [&mut original, &mut control] {
                let points = (0..=100)
                    .map(|id| VfxBinderTargetSnapshot {
                        id,
                        matrix: VfxBinderMatrix::IDENTITY,
                    })
                    .collect::<Vec<_>>();
                let x = 2.0 + frame as f32 * 0.125;
                p.set_scene_endpoint(
                    CASTER,
                    glam::Mat4::from_translation(glam::vec3(x, 1., -2.)),
                    points.clone(),
                )?;
                p.set_scene_endpoint(
                    TARGET,
                    glam::Mat4::from_translation(glam::vec3(x + 4., 2., -1.)),
                    points,
                )?;
                p.set_camera_view(camera(1.))?;
                p.advance_to(f64::from(frame) / 30.)?;
                assert!(
                    p.live
                        .iter()
                        .all(|instance| instance.playback.fallback_reason().is_none()),
                    "{path}: {:?}",
                    p.diagnostics
                );
                let (quads, _) = p.sample();
                let positions = quads
                    .into_iter()
                    .filter(|q| q.particle_index == particle)
                    .flat_map(|q| {
                        std::iter::once(q.position).chain(q.polyline.into_iter().flat_map(|line| {
                            line.positions
                                .into_iter()
                                .take(usize::from(line.point_count))
                        }))
                    })
                    .collect::<Vec<_>>();
                samples.push(positions);
            }
            assert_eq!(samples[0].len(), samples[1].len(), "{path}");
            compared += samples[0].len();
            for (a, b) in samples[0].iter().flatten().zip(samples[1].iter().flatten()) {
                assert!(a.is_finite() && b.is_finite());
                peak_delta = peak_delta.max((a - b).abs());
            }
        }
        eprintln!("{path} {compared} peak_delta={peak_delta}");
        assert!(
            compared > 0 && peak_delta > 0.,
            "{path}: {compared}, {peak_delta}"
        );
    }
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires original Win32 SqPack in XIV_GAME_DIR"]
fn retail_degenerate_draws_preserve_finite_siblings_in_c012() -> Result<()> {
    use crate::assets::resource::SqPackResource;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let malformed_angle = "vfx/common/eff/m0741_stlp_dance_c0r1.avfx";
    for (path, clear_angle) in [
        ("vfx/monster/m0233/eff/m0233sp07c0f.avfx", false),
        ("vfx/monster/m0598/eff/m0598sp24c2_n1.avfx", false),
        ("vfx/monster/m0236/eff/m0236_sp15_c3_n1.avfx", false),
        ("vfx/monster/m0754/eff/m0754_sp003_r1.avfx", false),
        ("vfx/monster/m0177/eff/m0177sp_29c2p.avfx", false),
        ("vfx/cut/aktkmk/aktkmk10830/eff/aktkmk10830_08a.avfx", false),
        (malformed_angle, false),
        (malformed_angle, true),
    ] {
        let (mut player, draw) = retail_scene_action(&mut game, path, [0.; 3], vec![])?;
        if path == malformed_angle {
            let angle =
                &mut player.assets[0].file.emitters[3].emitter_items[0].by_injection_angle[1];
            assert_eq!(angle.to_bits(), 0xffff_ff88);
            if clear_angle {
                *angle = 0.;
            }
        }
        let points = (0..=100)
            .map(|id| VfxBinderTargetSnapshot {
                id,
                matrix: VfxBinderMatrix::IDENTITY,
            })
            .collect::<Vec<_>>();
        player.set_scene_endpoint(CASTER, glam::Mat4::IDENTITY, points.clone())?;
        player.set_scene_endpoint(
            TARGET,
            glam::Mat4::from_translation(glam::vec3(3., 0., -1.)),
            points,
        )?;
        player.set_camera_view(camera(1.))?;
        let mut packets = 0;
        let mut child_meshes = 0;
        for frame in 0..=30 {
            player.advance_to(f64::from(frame) / 30.)?;
            assert!(!player.live.is_empty(), "{path} frame {frame}");
            assert!(
                player
                    .live
                    .iter()
                    .all(|instance| instance.playback.fallback_reason().is_none()),
                "{path} {:?}",
                player.diagnostics
            );
            let (quads, meshes) = player.sample();
            packets += quads.len() + meshes.len();
            child_meshes += meshes.iter().filter(|m| m.particle_index == 1).count();
            assert!(
                quads
                    .iter()
                    .map(|q| q.position)
                    .chain(meshes.iter().map(|m| m.position))
                    .flatten()
                    .all(f32::is_finite),
                "{path} frame {frame}"
            );
        }
        assert!(
            packets > 0 && draw.textures.iter().any(Option::is_some),
            "{path}"
        );
        if path == malformed_angle {
            assert_eq!(child_meshes > 0, clear_angle);
        }
        eprintln!(
            "{path} clear_angle={clear_angle}, {packets} finite packets, {child_meshes} Ptcl[1] meshes"
        );
    }
    Ok(())
}

#[test]
fn preview_accepts_host_action_end_and_loop_range() {
    let preview: Preview = serde_json::from_value(serde_json::json!({
        "units_per_second": 30,
        "bindings": [],
        "enabled_tracks": [],
        "actionEnd": 2.8667,
        "loopRange": [0.0, 2.8667]
    }))
    .unwrap();
    assert_eq!(preview.action_end, Some(2.8667));
    assert_eq!(preview.loop_range, Some([0.0, 2.8667]));
}

#[test]
fn persistent_infinite_cue_lives_across_skeletal_loops() {
    let (end, persistent) =
        super::cue_lifetime(true, 0.0333, 1.0, Some(2.8667), Some([0., 2.8667]));
    assert!(end.is_infinite());
    assert!(persistent);

    let (end, persistent) = super::cue_lifetime(true, 0.0333, 1.0, Some(2.8667), None);
    assert_eq!(end, 2.8667);
    assert!(!persistent);

    let (finite_end, finite_persistent) =
        super::cue_lifetime(false, 0.0333, 1.0, Some(2.8667), Some([0., 2.8667]));
    assert_eq!(finite_end, 1.0);
    assert!(!finite_persistent);

    let (end, persistent) = super::cue_lifetime(true, 3.0, 4.0, Some(5.0), Some([0., 2.8667]));
    assert_eq!(end, 5.0);
    assert!(!persistent);
}

#[test]
fn infinite_avfx_timeline_is_detected_for_action_lifetime() {
    let mut file = AvfxFile::default();
    assert!(!super::avfx_has_infinite_timeline(&file));
    file.timelines.push(AvfxTimeline {
        items: vec![AvfxTimelineItem {
            enabled: true,
            start_time: 0,
            end_time: -1,
            binder_index: 0,
            effector_index: -1,
            emitter_index: 0,
            platform: 0,
            clip_index: -1,
        }],
        ..Default::default()
    });
    assert!(super::avfx_has_infinite_timeline(&file));
    file.timelines[0].items[0].end_time = 30;
    assert!(!super::avfx_has_infinite_timeline(&file));
}

#[test]
fn scene_surface_plan_keeps_distinct_summons_and_updates_replaced_hosts() -> Result<()> {
    use super::surfaces::{SurfaceHost, SurfaceModels};
    use crate::assets::{AssetId, AvfxParticleData, WeaponVfxModelTargets};
    use crate::render::model::ModelCacheKey;
    use crate::scene::InstanceId;
    let mut player = player()?;
    let asset = &mut player.assets[0];
    asset.aura_textures = Some(Vec::new());
    asset.file.particles[0].data = AvfxParticleData::Dissolve(Default::default());
    if let AvfxParticleData::Dissolve(data) = &mut asset.file.particles[0].data {
        data.dissolve_target = 2 | 8;
    }
    let [hand, first, second] = [1, 2, 3].map(InstanceId);
    let host = SurfaceHost {
        models: [vec![], vec![hand], vec![], vec![]],
        targets: WeaponVfxModelTargets { weapon: Some("hand".into()), ..Default::default() },
        summons: vec![([0., 0.2], "first".into(), first), ([0.3, 0.4], "second".into(), second)],
    };
    let models = [(hand, "hand"), (first,"first"), (second,"second")].into_iter().map(|(id,path)| {
        (id, SurfaceModels { dissolve: [path.to_owned()].into(), ..Default::default() })
    }).collect();
    let mut keys: HashMap<_,_> = [hand,first,second].into_iter().map(|id|(id,ModelCacheKey {
        asset: AssetId::from_key("original"), prepared: Default::default(), skeleton: None,
    })).collect();
    let hosts: HashMap<_,_> = [(CASTER,host)].into();
    let plan = player.prepare_scene_surfaces(1, hosts.clone(),keys.clone(), &models,None);
    let cue = &player.cues[0];
    assert_eq!(cue.aura_slots,[10,0]);
    assert!(cue.surface_input(0,0.1).character.unwrap().surfaces[3].is_some());
    assert!(cue.surface_input(0,0.2).character.unwrap().surfaces[3].is_none());
    assert_ne!(cue.surface_input(0,0.1).character.unwrap().surfaces[3], cue.surface_input(0,0.3).character.unwrap().surfaces[3]);
    let original = cue.surface_generation[0];
    keys.get_mut(&hand).unwrap().asset = AssetId::from_key("replacement");
    let next = player.prepare_scene_surfaces(2, hosts, keys, &models, Some(&plan));
    assert_ne!(plan.generation, next.generation);
    assert_ne!(original, player.cues[0].surface_generation[0]);
    Ok(())
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
#[ignore = "requires XIV_GAME_DIR, Win32 2026.11.03"]
fn retail_linked_child_emitters_resolve_at_the_authored_or_delayed_frame() -> Result<()> {
    use crate::assets::{resource::Platform, sqpack::read_entry};
    use crate::assets::avfx::{VfxRuntime, VfxTraceAction, VfxTraceTarget};
    let game = std::path::PathBuf::from(std::env::var("XIV_GAME_DIR")?);
    let mut archive = std::fs::File::open(game.join("sqpack/ffxiv/080000.win32.dat0"))?;
    let file = AvfxFile::parse(&read_entry(Platform::Win32, &mut archive, 1290268032)?)?;
    let items = &file.emitters[7].emitter_items;
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|i| i.enabled && i.parameter_link == 15 && i.create_time == 1 && i.generate_delay == 0));
    for delay in [0, 3] {
        let mut file = file.clone();
        for item in &mut file.emitters[7].emitter_items {
            item.generate_delay = delay;
        }
        let trace = VfxRuntime::new(&file).trace_emitter_updates(7, 60., &[1. / 30.; 6])
            .map_err(anyhow::Error::msg)?;
        let births: Vec<_> = trace.events.iter()
            .filter(|e| e.emitter_index == 7 && e.action == VfxTraceAction::Create && e.target == VfxTraceTarget::Emitter)
            .map(|e| (e.update, e.target_index)).collect();
        assert_eq!(births, [(delay as usize, 8), (delay as usize, 9)]);
    }
    Ok(())
}
