//! Bind a selected CTTL body track to a dressed scene actor.
use super::{
    Actor,
    player::{Cue, CutscenePlayer, Frame},
    row_fields,
};
use crate::{
    animation::PapPose,
    assets::{
        Assets, CharacterCustomize, character_skeleton_path,
        loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
        resource::Resource,
    },
    scene::{EntitySpec, InstanceId, Scene, actor::ActorAssets},
};
use anyhow::{Context, Result, ensure};
use glam::{EulerRot, Mat4, Quat, Vec3};

impl Actor {
    /// Human event NPC appearance and five armor slots. NPCs with no NpcEquip
    /// reference store their armor inline in ENpcBase.
    pub fn dressed_npc(self, source: &mut impl Resource) -> Result<DressedCharacterLoadRequest> {
        let npc = self.npc_model(source)?.context("not an event NPC")?;
        ensure!(npc.model.type_id == 1, "not a human NPC");
        let bytes = row_fields::<26>(
            source,
            "enpcbase",
            self.base_id,
            std::array::from_fn(|i| (36 + i, 202 + i as u16)),
        )?;
        let mut customize =
            CharacterCustomize::from_bytes(&bytes.map(|b| b as u8)).map_err(anyhow::Error::msg)?;
        // ENpcBase uses the one-based face number (e.g. c0901 f0104).
        // The assembly request takes a zero-based face index.
        customize.head = customize.head.checked_sub(1).context("missing NPC face")?;
        let (sheet, id, first, offset, dye) = if npc.npc_equip == 0 {
            ("enpcbase", self.base_id, 71, 148, 233)
        } else {
            ("npcequip", npc.npc_equip, 6, 16, 64)
        };
        let fields = row_fields::<15>(
            source,
            sheet,
            id,
            std::array::from_fn(|n| {
                let i = n / 3;
                let column = first + i * 3 + if i == 0 { 0 } else { 2 };
                (
                    column + n % 3,
                    match n % 3 {
                        0 => offset + 4 * i as u16,
                        1 => dye + i as u16,
                        _ => dye + 10 + i as u16,
                    },
                )
            }),
        )?;
        let equipment = fields
            .chunks_exact(3)
            .zip([3, 4, 5, 7, 8])
            .filter(|(p, _)| p[0] as u16 != 0)
            .map(|(p, slot)| DressedEquipmentPiece {
                item_id: 0,
                item_name: String::new(),
                model_main: p[0].into(),
                model_sub: 0,
                equip_slot_category: slot,
                stain_ids: [p[1] as u8, p[2] as u8],
            })
            .collect();
        Ok(
            DressedCharacterLoadRequest::new(customize, format!("ENpcBase {}", self.base_id))
                .with_equipment(equipment),
        )
    }
}

struct BodyClip {
    start: f64,
    end: f64,
    from: f64,
    to: f64,
    pose: PapPose,
    cycle: Vec3,
    first: Vec3,
}

impl BodyClip {
    // C010 source range in 30 Hz frames. Accumulate complete cycles without
    // incrementally integrating deltas, so seeking backwards is deterministic.
    fn sample(&mut self, time: f64) -> Result<Vec3> {
        let t = (time - self.start) / (self.end - self.start);
        let seconds = (self.from + (self.to - self.from) * t) / 30.;
        let duration = self.pose.duration_seconds();
        let loops = seconds.div_euclid(duration);
        self.pose.sample(seconds.rem_euclid(duration))?;
        Ok(self.cycle * loops as f32
            + self
                .pose
                .bone_world(b"n_throw")
                .context("missing root")?
                .w_axis
                .truncate())
    }
}

pub struct ActorBinding {
    pub entity: InstanceId,
    actor: Actor,
    clips: Vec<BodyClip>,
}

impl CutscenePlayer {
    /// The host selects the body TMTR and supplies PAP files by C010 record name.
    /// Missing or overlapping records fail before spawning an entity.
    pub fn bind_actor<R: Resource>(
        &self,
        source: &mut R,
        scene: &mut Scene,
        assets: &mut Assets,
        actor: Actor,
        track: u16,
        request: &DressedCharacterLoadRequest,
        mut pap: impl FnMut(&mut R, &str) -> Result<Vec<u8>>,
    ) -> Result<ActorBinding> {
        let sklb = source.read(&character_skeleton_path(request.customize.race_code()))?;
        let mut clips = Vec::new();
        for e in self
            .events()
            .iter()
            .filter(|e| e.actor == actor && e.track == track)
        {
            let Cue::Clip { name, from, to } = &e.cue else {
                continue;
            };
            ensure!(
                e.end > e.start
                    && clips
                        .last()
                        .is_none_or(|c: &BodyClip| c.end <= e.start.into()),
                "invalid or overlapping body track"
            );
            let mut pose = PapPose::named(&sklb, pap(source, name)?, name.as_bytes())?;
            let duration = pose.duration_seconds();
            ensure!(
                duration > 0. && duration.is_finite(),
                "invalid PAP duration"
            );
            let mut root = |t| -> Result<Vec3> {
                pose.sample(t)?;
                Ok(pose
                    .bone_world(b"n_throw")
                    .context("missing PAP root")?
                    .w_axis
                    .truncate())
            };
            let first = root(0.)?;
            let cycle = root(duration)? - first;
            clips.push(BodyClip {
                start: e.start.into(),
                end: e.end.into(),
                from: (*from).into(),
                to: (*to).into(),
                pose,
                cycle,
                first,
            });
        }
        ensure!(!clips.is_empty(), "missing body track");
        let entity = scene.spawn(
            assets,
            EntitySpec::default(),
            ActorAssets::load(source, request)?,
        )?;
        Ok(ActorBinding {
            entity,
            actor,
            clips,
        })
    }
}

impl ActorBinding {
    /// Apply C018 as an absolute placement, then add PAP root translation
    /// since that placement. Strip root translation from the skinned pose.
    pub fn apply(&mut self, frame: &Frame<'_>, scene: &mut Scene, assets: &Assets) -> Result<Mat4> {
        let time = frame.time;
        let (base, since) = if let Some(p) = frame.actors.get(&self.actor.key) {
            let [x, y, z] = p.rotation;
            (
                Mat4::from_scale_rotation_translation(
                    p.scale.into(),
                    Quat::from_euler(EulerRot::XYZ, x, y, z),
                    p.translation.into(),
                ),
                *frame
                    .placed_at
                    .get(&self.actor.key)
                    .context("missing placement time")? as f64,
            )
        } else {
            (Mat4::IDENTITY, f64::NEG_INFINITY)
        };
        let sk = assets.skeleton(
            scene
                .entity(self.entity)
                .and_then(|e| e.skeleton)
                .context("missing actor skeleton")?,
        )?;
        let mut delta = Vec3::ZERO;
        let mut active = false;
        for c in &mut self.clips {
            if time < c.start || since >= c.end {
                continue;
            }
            let origin = c.sample(since.max(c.start))?;
            delta += c.sample(time.min(c.end))? - origin;
            if time < c.end {
                let mut locals = c
                    .pose
                    .local_pose(sk.bone_names.iter().map(|s| s.as_bytes()))?;

                let i = sk.bone_index("n_root").context("missing actor root")?;
                // n_throw and n_hara carry the same travel on the run clip.
                // Cancel it once above both siblings to keep the hip oscillation.
                let travel = c
                    .pose
                    .bone_world(b"n_throw")
                    .context("missing motion bone")?
                    .w_axis
                    .truncate()
                    - c.first;
                for (v, d) in locals[10 * i..10 * i + 3].iter_mut().zip(travel.to_array()) {
                    *v -= d;
                }
                scene.set_actor_locals(assets, self.entity, &locals)?;
                active = true;
            }
        }
        if !active {
            scene.clear_actor_pose(self.entity)?
        }
        let transform = base * Mat4::from_translation(delta);
        scene.set_transform(self.entity, transform)?;
        Ok(transform)
    }
}
