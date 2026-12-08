//! Absolute-time sampling of actor commands. Endpoints hold until the next
//! command on the channel, or until the enclosing call or action is removed.
use super::{Link, Preview, window};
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
            if let Operation::Move { keys, .. } = &op {
                ensure!(
                    !keys.is_empty()
                        && keys.len() <= 4096
                        && keys.windows(2).all(|p| p[0][0] < p[1][0]),
                    "invalid movement curve"
                );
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
            let u = if c.end > c.start {
                ((t - c.start) / (c.end - c.start)).min(1.) as f32
            } else {
                1.
            };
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

    pub fn displacement(&self, t: f64) -> f32 {
        self.active(t)
            .filter_map(|c| {
                let Operation::Move { backwards, keys } = &c.op else {
                    return None;
                };
                let frame = ((t.min(c.end) - c.start) * self.rate) as f32;
                let distance = sample_curve(keys, frame) - sample_curve(keys, 0.);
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

// TMFC key layout in the manifest is [frame, value, incoming slope, outgoing slope, mode].
fn sample_curve(keys: &[[f32; 5]], frame: f32) -> f32 {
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
