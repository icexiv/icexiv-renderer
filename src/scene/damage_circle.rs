//! Bone-local MDL bounds consumed by the Apricot action listener at ElementId 61.
use crate::assets::{
    ModelSkeleton,
    avfx::{
        VfxBinderMatrix, VfxBinderTargetSnapshot, VfxDamageCircleBox, VfxDamageCircleGeometry,
        VfxDamageCircleModel,
    },
    resource::Resource,
};
use anyhow::{Context, Result};
use glam::{Mat4, Vec3};

#[derive(Default)]
pub(super) struct DamageCircleRig {
    boxes: Vec<(Option<usize>, [f32; 3], [f32; 3])>,
    local_bounds: Option<(Vec3, Vec3)>,
}

impl DamageCircleRig {
    pub(super) fn load<R: Resource>(
        source: &mut R,
        paths: &[String],
        skeleton: &ModelSkeleton,
    ) -> Result<Self> {
        let mut rig = Self::default();
        for path in paths.iter().filter(|p| p.ends_with(".mdl")) {
            let raw = source.read(path)?;
            rig.append(&raw, |name| skeleton.bone_index(name))
                .with_context(|| path.clone())?;
        }
        Ok(rig)
    }

    pub(super) fn append(
        &mut self,
        raw: &[u8],
        resolve_bone: impl Fn(&str) -> Option<usize>,
    ) -> Result<()> {
        let mdl = icexiv_data::mdl::Mdl::parse(raw)?;
        // 0x140322fb8 assigns the first raw box to ModelResource+0x160.
        // Four 32-byte boxes precede the per-bone array at +0x180.
        let model = mdl.bounding_box(0)?;
        let (lo, hi) = (Vec3::from_slice(&model.min), Vec3::from_slice(&model.max));
        if lo.is_finite() && hi.is_finite() && lo.cmple(hi).all() {
            self.local_bounds = Some(
                self.local_bounds
                    .map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))),
            );
        }
        for i in 0..mdl.bone_count() {
            let name = std::str::from_utf8(mdl.bone_name(i)?)?;
            let bone = resolve_bone(name);
            let bbox = mdl.bounding_box(4 + i)?;
            let lo = Vec3::from_slice(&bbox.min);
            let hi = Vec3::from_slice(&bbox.max);
            if lo.is_finite() && hi.is_finite() && lo.cmple(hi).all() {
                self.boxes.push((bone, lo.into(), hi.into()));
            }
        }
        Ok(())
    }

    pub(super) fn posed(
        &self,
        skeleton: &ModelSkeleton,
        bones: &[[f32; 16]],
        world: Mat4,
        elements: &[VfxBinderTargetSnapshot],
    ) -> Option<VfxDamageCircleModel> {
        let point = elements
            .iter()
            .find(|e| e.id == 29)
            .map(|e| e.matrix.position);
        let center = point
            .or_else(|| {
                let i = skeleton.bone_index("n_hara")?;
                let pose = Mat4::from_cols_array(bones.get(i)?);
                Some(world.transform_point3(pose.w_axis.truncate()).into())
            })
            .or_else(|| {
                let (lo, hi) = self.local_bounds?;
                // When n_hara is absent, 0x14043dc70 copies the local bound
                // sphere directly into the field read at 0x140432a4b.
                Some(((lo + hi) * 0.5).into())
            })?;
        let (_, rotation, _) = world.to_scale_rotation_translation();
        let bounds = self
            .boxes
            .iter()
            .filter_map(|&(bone, min, max)| {
                // 0xffff entries use the identity world matrix at 0x14027388b.
                let m = match bone {
                    Some(i) => world * Mat4::from_cols_array(bones.get(i)?),
                    None => Mat4::IDENTITY,
                };
                Some(VfxDamageCircleBox {
                    min,
                    max,
                    transform: VfxBinderMatrix {
                        basis: [
                            m.x_axis.truncate().into(),
                            m.y_axis.truncate().into(),
                            m.z_axis.truncate().into(),
                        ],
                        position: m.w_axis.truncate().into(),
                    },
                })
            })
            .collect();
        Some(VfxDamageCircleModel {
            center,
            rotation: rotation.to_array(),
            bounds: VfxDamageCircleGeometry::BoneBoxes(bounds),
        })
    }
}

/// Standalone previews keep their own rig when there is no scene entity.
pub(super) struct PosedDamageCircle {
    pub(super) rig: DamageCircleRig,
    pub(super) skeleton: ModelSkeleton,
    pub(super) pose: crate::assets::SkeletonPose,
    pub(super) points: Vec<crate::assets::avfx::VfxBindPoint>,
}

impl PosedDamageCircle {
    pub(super) fn load<R: Resource>(
        source: &mut R,
        paths: &[String],
        skeleton: &ModelSkeleton,
        points: Vec<crate::assets::avfx::VfxBindPoint>,
    ) -> Result<Self> {
        Ok(Self {
            rig: DamageCircleRig::load(source, paths, skeleton)?,
            pose: crate::assets::SkeletonPose::rest_pose(skeleton),
            skeleton: skeleton.clone(),
            points,
        })
    }
    pub(super) fn model(&self) -> Result<Option<VfxDamageCircleModel>> {
        let elements =
            crate::assets::bind_point_pose_targets(&self.points, &self.skeleton, &self.pose)
                .map_err(anyhow::Error::msg)?;
        Ok(self.rig.posed(
            &self.skeleton,
            &crate::assets::world_matrices(&self.skeleton, &self.pose),
            Mat4::IDENTITY,
            &elements,
        ))
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::assets::{
        CharacterCustomize, DressedCharacterLoadRequest, DressedEquipmentPiece,
        resource::SqPackResource,
    };
    use crate::scene::{
        EffectPlayer,
        actor::ActorAssets,
        entities::{Endpoint, NodeSpec},
        timeline::{ActionPlayer, BindTarget, DrawAssets},
    };
    use serde_json::json;

    fn damage_action(caster: [f32; 3]) -> Result<(ActionPlayer, DrawAssets)> {
        fn block(key: &str, payload: &[u8]) -> Vec<u8> {
            let mut tag = [b' '; 4];
            tag[..key.len()].copy_from_slice(key.as_bytes());
            tag.reverse();
            let mut out = tag.to_vec();
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(payload);
            out.resize(out.len().next_multiple_of(4), 0);
            out
        }
        let f = |key, value: i32| block(key, &value.to_le_bytes());
        let curve = |key, value: f32| {
            let mut bytes = [0; 16];
            bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
            bytes[12..].copy_from_slice(&value.to_le_bytes());
            block(key, &block("Keys", &bytes))
        };
        let file = block(
            "AVFX",
            &[
                block(
                    "Schd",
                    &block("Item", &[f("bEna", 1), f("TlNo", 0)].concat()),
                ),
                block(
                    "TmLn",
                    &block(
                        "Item",
                        &[f("bEna", 1), f("EdTm", -1), f("EmNo", 0), f("BdNo", 0)].concat(),
                    ),
                ),
                block(
                    "Bind",
                    &[
                        f("BnVr", 0),
                        f("Life", -1),
                        block("Data", &curve("SpS", 1.)),
                        block("PrpS", &[f("BPT", 1), f("BPTP", 2)].concat()),
                    ]
                    .concat(),
                ),
                block(
                    "Emit",
                    &[
                        f("EVT", 1),
                        f("Life", 60),
                        curve("CrC", 1.),
                        curve("CrI", 100.),
                        block("ItPr", &[f("bEnb", 1), f("TgtB", 0)].concat()),
                    ]
                    .concat(),
                ),
                block(
                    "Ptcl",
                    &[f("PrVT", 8), f("Life", 60), f("RMT", 0), block("Data", &[])].concat(),
                ),
            ]
            .concat(),
        );
        let cue = json!([{"avfx":"damage.avfx","chain":[{"tmb":"test","actor":0,"track":0,"command":1,
            "actor_start":0,"track_start":0,"start":0,"duration":60,"ability_delay":0}],
            "targets":[{"origin":1,"kind":0,"id":-1},{"origin":2,"kind":0,"id":-1}],
            "color":[1,1,1,1],"visibility":1,"scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0]}]);
        let config = json!({"units_per_second":30,"bindings":[
            {"target":{"origin":1,"kind":0,"id":-1},"position":caster},
            {"target":{"origin":2,"kind":0,"id":-1},"position":[0,0,0]}],
            "controllers":[{"occurrence":0,"manager_ready":false}]});
        ActionPlayer::load(
            serde_json::from_value(cue)?,
            serde_json::from_value(config)?,
            |_| Ok(file.clone()),
        )
    }

    #[test]
    #[ignore = "requires XIV_GAME_DIR and native wgpu"]
    fn dressed_actor_supplies_posed_mdl_bounds_to_c012() -> Result<()> {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(run_actor)?
            .join()
            .expect("actor thread panicked")
    }

    fn run_actor() -> Result<()> {
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let request = DressedCharacterLoadRequest::new(
            CharacterCustomize {
                race: 1,
                gender: 0,
                age: 1,
                height: 50,
                tribe: 1,
                head: 1,
                hair: 1,
                ..Default::default()
            },
            "damage target",
        )
        .with_equipment(vec![DressedEquipmentPiece {
            item_id: 7540,
            item_name: "Spring Dress".into(),
            model_main: 65677,
            model_sub: 0,
            equip_slot_category: 4,
            stain_ids: [0; 2],
        }]);
        let actor = ActorAssets::load(&mut game, &request)?;
        let pose = actor.skeleton.scaled_rest_pose();
        let roots: Vec<_> = actor
            .skeleton
            .parent_indices
            .iter()
            .enumerate()
            .filter_map(|(i, parent)| (*parent < 0).then_some(i))
            .collect();
        let locals: Vec<_> = (0..pose.bone_count())
            .flat_map(|i| {
                let t = pose.transform(i).unwrap();
                t.translation.into_iter().chain(t.rotation).chain(t.scale)
            })
            .collect();
        let device_instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(device_instance.request_adapter(&Default::default()))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: crate::render::ModelRenderContext::required_limits(
                    adapter.limits(),
                ),
                ..Default::default()
            }))?;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let output = device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 1,
                },
                dimension: wgpu::TextureDimension::D2,
                format,
                mip_level_count: 1,
                sample_count: 1,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let mut scene = EffectPlayer::new_empty(device, queue, format);
        let world = Mat4::from_rotation_translation(
            glam::Quat::from_rotation_y(0.45),
            Vec3::new(2., 0., 1.),
        );
        let mut spec = NodeSpec {
            id: "actor".into(),
            transform: Some(world.to_cols_array()),
            ..Default::default()
        };
        spec.endpoints.push(Endpoint {
            target: BindTarget {
                origin: 2,
                kind: 0,
                id: -1,
            },
            anchor: None,
            owner: Some("actor".into()),
        });
        let lifted = std::rc::Rc::new(std::cell::Cell::new(false));
        let sample_lifted = lifted.clone();
        scene.add_scene_actor(spec, actor, move |_| {
            let mut sampled = locals.clone();
            if sample_lifted.get() {
                for &root in &roots {
                    sampled[root * 10 + 1] += 0.35;
                }
            }
            Ok(sampled)
        })?;
        let cast = |v: [f32; 3]| world.transform_point3(v.into()).to_array();
        let mut hits = vec![];
        for (from, z) in [(false, 4.), (false, -4.), (true, 4.)] {
            lifted.set(from);
            scene.frame(&output, [64, 64], 0., 0., 3.2, 1. / 30., true)?;
            let reference = cast([0., if from { 1.35 } else { 1. }, z]);
            let (action, draw) = damage_action(reference)?;
            assert!(action.uses_damage_circle());
            scene.play_entity_action("actor", action, draw)?;
            scene.frame(&output, [64, 64], 0., 0., 3.2, 0., true)?;
            scene.frame(&output, [64, 64], 0., 0., 3.2, 1. / 30., true)?;
            let (quads, _) = scene.entity_program("actor")?.sample();
            assert!(!quads.is_empty(), "C012 target produced no quad");
            hits.push(world.inverse().transform_point3(quads[0].position.into()));
        }
        eprintln!("posed Spring Dress damage-circle hits: {:?}", hits);
        assert!(
            hits[0].z > hits[1].z + 0.05,
            "opposite casters must hit different posed surfaces: {hits:?}"
        );
        assert!(hits.iter().all(|p| p.y > 0.2 && p.length() < 3.));
        assert!(
            (hits[2] - hits[0] - Vec3::Y * 0.35).length() < 1e-4,
            "posed root lift: {hits:?}"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires XIV_GAME_DIR"]
    fn monster_mdl_bounds_follow_the_bound_joint() -> Result<()> {
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let spec = serde_json::from_value(
            json!({"kind":"chara", "modelId":29, "baseId":1,"variantId":1}),
        )?;
        let object = EffectPlayer::prepare_object(&mut game, &spec, None, 0, |_, _, _| ())?;
        let mut owner = object
            .damage_circle
            .context("m0029 base skeleton and MDL")?;
        let raw = game.read("chara/monster/m0029/obj/body/b0001/model/m0029b0001.mdl")?;
        let mdl = icexiv_data::mdl::Mdl::parse(&raw)?;
        let (slot, bone, raw_bounds) = (0..mdl.bone_count())
            .find_map(|i| {
                let name = std::str::from_utf8(mdl.bone_name(i).ok()?).ok()?;
                let bone = owner.skeleton.bone_index(name)?;
                let bounds = mdl.bounding_box(4 + i).ok()?;
                (bounds.min[1] < bounds.max[1]).then_some((i, bone, bounds))
            })
            .context("m0029 needs a mapped bone with nonempty raw MDL bounds")?;
        let sample = |owner: &PosedDamageCircle| -> Result<_> {
            let model = owner.model()?.context("missing center")?;
            let VfxDamageCircleGeometry::BoneBoxes(bounds) = model.bounds else {
                anyhow::bail!("monster requires bone bounds")
            };
            Ok(bounds[slot].clone())
        };
        let first = sample(&owner)?;
        assert_eq!(first.min, raw_bounds.min[..3]);
        assert_eq!(first.max, raw_bounds.max[..3]);
        let mut pose = owner.pose.transform(bone).context("joint pose")?;
        pose.translation[0] += 0.75;
        owner.pose.set_transform(bone, pose)?;
        let posed = sample(&owner)?;
        let bones = crate::assets::world_matrices(&owner.skeleton, &owner.pose);
        let expected = Mat4::from_cols_array(&bones[bone]).w_axis.truncate();
        assert!((Vec3::from(posed.transform.position) - expected).length() < 1e-5);
        assert!((Vec3::from(first.transform.position) - expected).length() > 0.2);
        Ok(())
    }
}
