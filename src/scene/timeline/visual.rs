//! Absolute-time sampling of actor commands. Endpoints hold until the next
//! command on the channel, or until the enclosing call or action is removed.
use super::{Link, Preview, window};
use crate::scene::CameraState;
use anyhow::{Result, ensure};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct VisualCommand {
    chain: Vec<Link>,
    #[serde(flatten)]
    op: Operation,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Operation {
    Material {
        slot: u32,
        parameter: u32,
        from: [f32; 4],
        to: [f32; 4],
    },
    Camera {
        from: CameraState,
        to: CameraState,
    },
    ActorScale {
        from: [f32; 3],
        to: [f32; 3],
    },
    Fade {
        from: f32,
        to: f32,
        mask: u32,
    },
    Color {
        from: [f32; 4],
        to: [f32; 4],
    },
    Move {
        backwards: bool,
        keys: Vec<[f32; 5]>,
    },
    Layout {
        binding_word: u32,
        layout: LayoutOperation,
    },
    Facing {
        keys: Vec<[f32; 5]>,
    },
    WeaponPart {
        part: u32,
        hide_start: bool,
        hide_end: bool,
    },
    WeaponAnimation {
        animation: u16,
        target: u16,
    },
}

/// Scene layout events need a host owning the referenced layout instance.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, serde::Serialize)]
#[serde(
    tag = "command",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LayoutOperation {
    Transform {
        translation: [f32; 3],
        rotation: [f32; 3],
        scale: [f32; 3],
    },
    EffectStart {
        time: f32,
        mode: u8,
    },
    EffectTrigger {
        trigger: i32,
    },
    GroupTimeline {
        wait_for_completion: bool,
        selector: u8,
    },
    Control {
        flags: [u8; 4],
    },
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutCue {
    pub occurrence: usize,
    pub binding_word: u32,
    pub start: f64,
    pub end: f64,
    pub layout: LayoutOperation,
}

struct Cue {
    occurrence: usize,
    start: f64,
    end: f64,
    scope_start: f64,
    scope_end: f64,
    op: Operation,
}

#[derive(Default)]
pub(crate) struct VisualTrack {
    cues: Vec<Cue>,
    rate: f64,
    pub end: f64,
}

/// Snapshot for a C031 host. Reconcile by occurrence and sample the child
/// animation at local_seconds. An absent target restores its base animation.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeaponAnimation {
    pub occurrence: usize,
    pub target: u16,
    pub animation: u16,
    pub local_seconds: f64,
}

/// Attachment chosen by the host for a decoded C031 target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationAttachment {
    MainWeaponOrPet,
    OffHand,
    Summon(u8),
}

impl WeaponAnimation {
    pub fn attachment(self) -> Option<AnimationAttachment> {
        match self.target {
            0 => Some(AnimationAttachment::MainWeaponOrPet),
            1 => Some(AnimationAttachment::OffHand),
            2 | 3 => Some(AnimationAttachment::Summon((self.target - 2) as u8)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Appearance {
    pub rgba: [f32; 4],
    pub hidden_parts: u32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            rgba: [1.; 4],
            hidden_parts: 0,
        }
    }
}

/// Host-authored channels use the same action clock and C002 scopes as TMB colors.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DirectorFrame {
    /// (host material slot, shader constant ID) → linear vector.
    pub materials: std::collections::BTreeMap<(u32, u32), [f32; 4]>,
    pub camera: Option<CameraState>,
    pub actor_scale: Option<[f32; 3]>,
}

impl super::ActionPlayer {
    pub fn director_frame(&self, seconds: f64) -> DirectorFrame {
        let mut frame = DirectorFrame::default();
        if self.visuals_ended {
            return frame;
        }
        let t = self.visual_time(seconds);
        for cue in self.visuals.active(t) {
            let u = cue.progress(t);
            let mix = |a: f32, b: f32| a * (1. - u) + b * u;
            match cue.op {
                Operation::Material {
                    slot,
                    parameter,
                    from,
                    to,
                } => {
                    frame.materials.insert(
                        (slot, parameter),
                        std::array::from_fn(|i| mix(from[i], to[i])),
                    );
                }
                Operation::Camera { from: a, to: b } => {
                    frame.camera = Some(CameraState {
                        yaw: mix(a.yaw, b.yaw),
                        pitch: mix(a.pitch, b.pitch),
                        roll: mix(a.roll, b.roll),
                        zoom: mix(a.zoom, b.zoom),
                        pan: std::array::from_fn(|i| mix(a.pan[i], b.pan[i])),
                    })
                }
                Operation::ActorScale { from, to } => {
                    frame.actor_scale = Some(std::array::from_fn(|i| mix(from[i], to[i])))
                }
                _ => {}
            }
        }
        frame
    }
}

impl Cue {
    fn progress(&self, t: f64) -> f32 {
        if self.end > self.start {
            ((t - self.start) / (self.end - self.start)).min(1.) as f32
        } else {
            1.
        }
    }
}

impl VisualTrack {
    pub fn new(commands: Vec<VisualCommand>, p: &Preview) -> Result<Self> {
        ensure!(commands.len() <= 4096, "visual command budget");
        let rate = p.units_per_second;
        let mut track = Self {
            rate,
            ..Default::default()
        };
        for (occurrence, VisualCommand { mut chain, op }) in commands.into_iter().enumerate() {
            let leaf = chain
                .last_mut()
                .ok_or_else(|| anyhow::anyhow!("empty visual chain"))?;
            ensure!(leaf.duration >= 0, "negative visual duration");
            let duration = leaf.duration;
            leaf.duration = duration.max(1);
            if chain.iter().any(|l| {
                l.conditions.as_ref().is_some_and(|v| !v.is_empty())
                    && (p.condition_inputs.is_none() || !p.enabled_tracks.is_empty())
                    && !p
                        .enabled_tracks
                        .iter()
                        .any(|(s, id)| s == &l.tmb && *id == l.track)
            }) {
                continue;
            }
            if window(&chain, &p.enabled_tracks, p.condition_inputs.as_ref())?.is_none() {
                continue;
            }
            let mut origin = 0i64;
            let mut scope_start = 0_f64;
            let mut scope_end = f64::INFINITY;
            for (i, l) in chain.iter().enumerate() {
                origin += i64::from(l.actor_start) + i64::from(l.track_start) + i64::from(l.start);
                if i + 1 < chain.len() {
                    scope_start = scope_start.max(origin as f64 / rate);
                    scope_end = scope_end.min((origin + i64::from(l.duration)) as f64 / rate);
                }
            }
            if let Operation::Move { keys, .. } | Operation::Facing { keys } = &op {
                ensure!(
                    !keys.is_empty()
                        && keys.len() <= 4096
                        && keys.windows(2).all(|p| p[0][0] < p[1][0]),
                    "invalid movement curve"
                );
            }
            match &op {
                Operation::Camera { from, to } => {
                    ensure!(from.zoom > 0. && to.zoom > 0., "invalid camera zoom")
                }
                Operation::ActorScale { from, to } => ensure!(
                    from.iter().chain(to).all(|&n| n > 0.),
                    "invalid actor scale"
                ),
                _ => {}
            }
            let start = origin as f64 / rate;
            let end = (origin + i64::from(duration)) as f64 / rate;
            track.end = track.end.max(end.min(scope_end));
            track.cues.push(Cue {
                occurrence,
                start,
                end,
                scope_start,
                scope_end,
                op,
            });
        }
        track.cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        Ok(track)
    }

    fn active(&self, t: f64) -> impl Iterator<Item = &Cue> {
        self.cues
            .iter()
            .take_while(move |c| c.start <= t)
            .filter(move |c| c.scope_start <= t && t < c.scope_end)
    }

    pub fn appearance(&self, t: f64, slot: u32) -> Appearance {
        let mut state = Appearance::default();
        let mut opacity = 1.;
        for c in self.active(t) {
            let u = c.progress(t);
            match &c.op {
                Operation::Fade { from, to, mask } if mask & slot != 0 => {
                    opacity = (from + (to - from) * u).clamp(0., 1.)
                }
                Operation::Color { from, to } => {
                    state.rgba = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * u)
                }
                Operation::WeaponPart {
                    part,
                    hide_start,
                    hide_end,
                } if (1..=5).contains(part) => {
                    let bit = 1 << (part + 4);
                    let hidden = if t < c.end { *hide_start } else { *hide_end };
                    if hidden {
                        state.hidden_parts |= bit
                    } else {
                        state.hidden_parts &= !bit
                    }
                }
                _ => {}
            }
        }
        state.rgba[3] *= opacity;
        state
    }

    pub fn visit_layout(&self, time: f64, mut visit: impl FnMut(LayoutCue)) {
        for cue in self.active(time) {
            if let Operation::Layout {
                binding_word,
                layout,
            } = cue.op
            {
                visit(LayoutCue {
                    occurrence: cue.occurrence,
                    binding_word,
                    start: cue.start.max(cue.scope_start),
                    end: cue.end.min(cue.scope_end),
                    layout,
                });
            }
        }
    }

    pub fn facing_progress(&self, t: f64) -> Option<f32> {
        self.active(t)
            .filter_map(|cue| {
                let Operation::Facing { keys } = &cue.op else {
                    return None;
                };
                let frame = ((t.min(cue.end) - cue.start) * self.rate) as f32;
                Some(sample_progress(keys, frame))
            })
            .last()
    }

    pub fn displacement(&self, t: f64) -> f32 {
        self.active(t)
            .filter_map(|c| {
                let Operation::Move { backwards, keys } = &c.op else {
                    return None;
                };
                let frame = ((t.min(c.end) - c.start) * self.rate) as f32;
                let distance = sample_progress(keys, frame) - sample_progress(keys, 0.);
                Some(if *backwards { -distance } else { distance })
            })
            .sum()
    }

    pub fn visit_animations(&self, t: f64, mut visit: impl FnMut(WeaponAnimation)) {
        let mut seen = std::collections::BTreeMap::new();
        for c in self.active(t) {
            if let Operation::WeaponAnimation { target, animation } = c.op {
                seen.insert(
                    target,
                    WeaponAnimation {
                        target,
                        animation,
                        occurrence: c.occurrence,
                        local_seconds: t - c.start,
                    },
                );
            }
        }
        for event in seen.into_values() {
            visit(event);
        }
    }
}

// C117/C177/C178 share the native progress controller (slot 27).
fn sample_progress(keys: &[[f32; 5]], frame: f32) -> f32 {
    sample_curve(keys, frame).clamp(0., 1.)
}

// TMFC key layout in the manifest is [frame, value, incoming slope, outgoing slope, mode].
pub(crate) fn sample_curve(keys: &[[f32; 5]], frame: f32) -> f32 {
    let i = keys.partition_point(|k| k[0] <= frame);
    if i == 0 {
        return keys[0][1];
    }
    let a = keys[i - 1];
    let Some(b) = keys.get(i) else { return a[1] };
    let dt = b[0] - a[0];
    let u = (frame - a[0]) / dt;
    if a[4] == 1. {
        return a[1] + (b[1] - a[1]) * u;
    }
    let v = 1. - u;
    v * v * ((1. + 2. * u) * a[1] + u * dt * a[3]) + u * u * ((3. - 2. * u) * b[1] - v * dt * b[2])
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    fn command(start: i16, duration: i32, mut op: Value) -> Value {
        op["chain"] = json!([{"tmb":"test","actor":1,"track":2,"command":3,"actor_start":0,
            "track_start":0,"start":start,"duration":duration,"ability_delay":0}]);
        op
    }
    fn player(commands: Vec<Value>) -> super::super::ActionPlayer {
        let preview = serde_json::from_value(
            json!({"units_per_second":1,"bindings":[],"visualCommands":commands}),
        )
        .unwrap();
        super::super::ActionPlayer::load(vec![], preview, |_| unreachable!())
            .unwrap()
            .0
    }
    #[test]
    fn director_samples_material_camera_scale_and_rewind() {
        let mut player = player(vec![
            command(
                2,
                4,
                json!({"kind":"material","slot":1,"parameter":42,"from":[1,1,1,0],"to":[0,1,0,1]}),
            ),
            command(
                2,
                4,
                json!({"kind":"camera","from":{"yaw":0,"pitch":0,"roll":0,"zoom":1,"pan":[0,0]},"to":{"yaw":2,"pitch":1,"roll":-1,"zoom":3,"pan":[2,4]}}),
            ),
            command(
                2,
                4,
                json!({"kind":"actorScale","from":[1,1,1],"to":[2,3,4]}),
            ),
        ]);
        let mid = player.director_frame(4.);
        assert_eq!(mid.materials[&(1, 42)], [0.5, 1., 0.5, 0.5]);
        assert_eq!(mid.actor_scale, Some([1.5, 2., 2.5]));
        assert_eq!(mid.camera.unwrap().pan, [1., 2.]);
        assert_eq!(player.director_frame(10.).camera.unwrap().zoom, 3.);
        assert_eq!(player.director_frame(1.), Default::default());
        assert_eq!(player.director_frame(4.), mid);
        player.end_commands();
        assert_eq!(player.director_frame(4.), Default::default());
    }

    #[test]
    fn overlapping_fades_hold_and_resample_through_rewind() {
        let mut p = player(vec![
            command(1, 4, json!({"kind":"fade","mask":15,"from":0,"to":1})),
            command(3, 2, json!({"kind":"fade","mask":1,"from":1,"to":0})),
            command(
                1,
                4,
                json!({"kind":"color","from":[1,1,1,1],"to":[3,1,2,1]}),
            ),
        ]);
        for _ in 0..2 {
            for (t, expected) in [
                (0., [1.; 4]),
                (1., [1., 1., 1., 0.]),
                (2., [1.5, 1., 1.25, 0.25]),
                (3., [2., 1., 1.5, 1.]),
                (4., [2.5, 1., 1.75, 0.5]),
                (6., [3., 1., 2., 0.]),
            ] {
                p.advance_to(t).unwrap();
                assert_eq!(p.visuals.appearance(t, 1).rgba, expected);
            }
            assert_eq!(p.visuals.appearance(4., 2).rgba[3], 0.75);
            p.reset();
        }
    }
    #[test]
    fn retail_c117_clamps_progress_before_applying_host_travel() {
        // SqPack 27221cf19f4f9c5c, command 15, TMFC 17.
        let keys = json!([
            [0, 0, 0, 0, 1],
            [10, 20, 0.100085206, 0.100085206, 1],
            [50, 20, 0, 0, 0]
        ]);
        let p = player(vec![command(
            10,
            10,
            json!({"kind":"move","backwards":false,"keys":keys}),
        )]);
        for (t, weight) in [(10., 0.), (10.25, 0.5), (11., 1.), (20., 1.), (10., 0.)] {
            assert_eq!(p.visuals.displacement(t), weight);
            assert_eq!(
                p.movement_position(t, glam::Vec3::ZERO, glam::Vec3::Z * 12., 2., 0.),
                Some(glam::Vec3::Z * (weight * 10.))
            );
        }
    }

    #[test]
    fn movement_parts_and_host_animation_are_absolute() {
        let movement = json!({"kind":"move","backwards":false,"keys":[[0,0,0,0,0],[4,1,0,0,0]]});
        let mut back = movement.clone();
        back["backwards"] = json!(true);
        let mut p = player(vec![
            command(0, 4, movement),
            command(4, 4, back),
            command(
                1,
                2,
                json!({"kind":"weaponPart","part":4,"hideStart":true,"hideEnd":false}),
            ),
            command(
                2,
                1,
                json!({"kind":"weaponAnimation","target":0,"animation":17}),
            ),
            command(
                4,
                1,
                json!({"kind":"weaponAnimation","target":0,"animation":18}),
            ),
        ]);
        for _ in 0..2 {
            for (t, d, hidden, anim) in [
                (0., 0., 0, None),
                (1., 0.15625, 256, None),
                (3., 0.84375, 0, Some((17, 1.))),
                (4., 1., 0, Some((18, 0.))),
                (6., 0.5, 0, Some((18, 2.))),
                (8., 0., 0, Some((18, 4.))),
            ] {
                p.advance_to(t).unwrap();
                assert_eq!(p.visuals.displacement(t), d);
                assert_eq!(p.visuals.appearance(t, 2).hidden_parts, hidden);
                let mut observed = Vec::new();
                p.visit_weapon_animations(t, |e| observed.push((e.animation, e.local_seconds)));
                assert_eq!(observed, anim.into_iter().collect::<Vec<_>>());
            }
            p.end_commands();
            p.visit_weapon_animations(8., |_| panic!("stale animation"));
            p.reset();
        }
    }
}

impl super::ActionPlayer {
    /// Evaluate the latest C117/C177 using the destination supplied by the host.
    /// Direction is already encoded by the two points, including for retreats.
    pub fn movement_position(
        &self,
        seconds: f64,
        start: glam::Vec3,
        target: glam::Vec3,
        stop: f32,
        ground_y: f32,
    ) -> Option<glam::Vec3> {
        if self.visuals_ended {
            return None;
        }
        let t = self.visual_time(seconds);
        let progress = self
            .visuals
            .active(t)
            .filter_map(|cue| {
                let Operation::Move { keys, .. } = &cue.op else {
                    return None;
                };
                let frame = ((t.min(cue.end) - cue.start) * self.visuals.rate) as f32;
                Some(sample_progress(keys, frame))
            })
            .last()?;
        Some(target_position(start, target, stop, progress, ground_y))
    }
}

/// C177 uses a host destination, not the preview's signed unit stride.
/// The caller supplies the effective stopping distance and current ground Y.
fn target_position(
    start: glam::Vec3,
    target: glam::Vec3,
    stop: f32,
    progress: f32,
    ground_y: f32,
) -> glam::Vec3 {
    let delta = target - start;
    let distance = (delta.length() - stop).max(0.) * progress.clamp(0., 1.);
    let mut position = start + delta.normalize_or_zero() * distance;
    position.y = ground_y;
    position
}

#[test]
fn target_progress_preserves_host_ground_and_standoff() {
    use glam::Vec3;
    let start = Vec3::new(1., 0., 2.);
    let target = Vec3::new(4., 0., 6.);
    assert_eq!(
        target_position(start, target, 1., 0.5, 7.),
        Vec3::new(2.2, 7., 3.6)
    );
    assert_eq!(target_position(start, target, 0., 20., 0.), target);
    assert_eq!(target_position(start, start, 1., 1., 0.), start);
}
