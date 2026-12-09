use crate::assets::avfx::{AvfxEffector, AvfxFile, AvfxParticleData, ParticleType};
use std::collections::VecDeque;

/// Fixed head slots retained permanently so root-cause initialization errors
/// (such as shader compilation failures) are never evicted by per-frame noise.
pub(super) const INITIAL_RETAINED_ENTRIES: usize = 16;
/// Sliding tail slots retained for the most recent subsequent errors.
pub(super) const RECENT_RING_ENTRIES: usize = 48;

/// Bounded diagnostic error buffer that permanently keeps the earliest errors
/// (`INITIAL_RETAINED_ENTRIES`) and stores subsequent errors in a sliding ring
/// (`RECENT_RING_ENTRIES`) while tracking how many middle entries were omitted.
#[derive(Debug, Default)]
pub(super) struct DiagnosticErrorLog {
    initial: Vec<String>,
    recent: VecDeque<String>,
    omitted: usize,
}

#[allow(dead_code)] // Used by the wasm32 web runtime and native unit tests.
impl DiagnosticErrorLog {
    pub(super) const fn new() -> Self {
        Self {
            initial: Vec::new(),
            recent: VecDeque::new(),
            omitted: 0,
        }
    }

    pub(super) fn push(&mut self, msg: String) {
        if self.initial.len() < INITIAL_RETAINED_ENTRIES {
            self.initial.push(msg);
            return;
        }
        if self.recent.len() >= RECENT_RING_ENTRIES {
            self.recent.pop_front();
            self.omitted = self.omitted.saturating_add(1);
        }
        self.recent.push_back(msg);
    }

    pub(super) fn omitted_count(&self) -> usize {
        self.omitted
    }

    pub(super) fn snapshot(&self) -> Vec<String> {
        let extra = usize::from(self.omitted > 0);
        let mut out = Vec::with_capacity(self.initial.len() + extra + self.recent.len());
        out.extend(self.initial.iter().cloned());
        if self.omitted > 0 {
            out.push(format!(
                "... ({} omitted; retained first {} and latest {}) ...",
                self.omitted,
                self.initial.len(),
                self.recent.len()
            ));
        }
        out.extend(self.recent.iter().cloned());
        out
    }
}

/// Drop conservative parser warnings for features connected by the scene renderer.
pub(super) fn retain_scene_gaps(file: &mut AvfxFile) {
    let warnings = std::mem::take(&mut file.warnings);
    file.warnings = warnings
        .into_iter()
        .filter(|warning| {
            !warning.contains("bATM=1 tone-map application is parsed but the VFX forward target")
                && !warning.contains("EnvT/DirT=")
                && !warning.contains("bAFg=1 requests particle fog")
                && !warning.contains("binder transform options have incomplete runtime support")
                && !warning.contains("binder position animation is parsed but unsupported")
                && !warning.contains("AvfxMain.DLST/PL1S/PL2S=")
                && !warning.contains("AvfxMain.bLTS=1")
                && !warning.contains("global fog")
                && !(warning.contains("AvfxMain.NCB/NCE=") && file.global.is_clip_own_setting)
                && !(warning.contains("AvfxMain.FCB/FCE=") && file.global.is_clip_own_setting)
                && !clip_is_applied(file, warning)
                && !depth_offset_is_rendered(file, warning)
                && !soft_particle_is_rendered(file, warning)
                && !scene_effector_is_sampled(file, warning)
                && !model_skin_is_rendered(file, warning)
                && !binder_motion_is_sampled(file, warning)
        })
        .collect();
}

/// Every connected geometry path carries the authored depth-offset lanes.
/// Decal/DecalRing apply them while reconstructing the projected volume;
/// ModelSkin uses the host mesh depth in its surface shading pass. The pinned parser's supported-type list predates these paths,
/// so drop only that specific false diagnostic.
fn depth_offset_is_rendered(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".DOTy/DpOf=") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        matches!(
            particle.particle_type,
            Some(
                ParticleType::Disc
                    | ParticleType::Polygon
                    | ParticleType::Line
                    | ParticleType::Laser
                    | ParticleType::Polyline
                    | ParticleType::Windmill
                    | ParticleType::Decal
                    | ParticleType::DecalRing
                    | ParticleType::ModelSkin
            )
        )
    })
}

/// Clip fade is applied to every geometry path that reaches a GPU instance.
/// Types the parser skips entirely keep their clip warning so the two gaps
/// are not collapsed into one claim.
fn clip_is_applied(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".bNea=1 near clip") && !warning.contains(".bFar=1 far clip") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        !matches!(
            particle.particle_type,
            None | Some(
                ParticleType::Parameter
                    | ParticleType::Reserve0
                    | ParticleType::ModelSkin
                    | ParticleType::Dissolve
                    | ParticleType::Unknown(_)
            )
        )
    })
}

/// Decal/DecalRing run the scene-depth soft fade through the projected path.
/// Other geometry already has its own soft pipeline.
fn soft_particle_is_rendered(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".DsSp=1") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        matches!(
            particle.particle_type,
            Some(ParticleType::Decal | ParticleType::DecalRing)
        )
    })
}

/// The scene consumes these typed payloads on its light, camera and post passes.
fn scene_effector_is_sampled(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".Data: effector data is retained") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Efct[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.effectors.get(index).is_some_and(AvfxEffector::has_scene_output)
}

/// Surface availability and material compatibility are checked on attachment.
fn model_skin_is_rendered(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains("ModelSkin targets client model-surface") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        matches!(
            &particle.data,
            AvfxParticleData::ModelSkin(data) if (1..=15).contains(&(data.aura_target & !0x3e0))
        )
    })
}

/// The data simulator consumes the explicit spring/carry/distance curves. A
/// Data block with only those known leaves has no additional motion left for
/// this preview to sample; unknown leaves keep the warning.
fn binder_motion_is_sampled(file: &AvfxFile, warning: &str) -> bool {
    let Some(rest) = warning.strip_prefix("Bind[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, rest)| {
            rest.starts_with(".Data: full binder motion")
                .then_some(index)
        })
        .and_then(|index| index.parse::<usize>().ok())
    else {
        return false;
    };
    let Some(data) = file
        .binders
        .get(index)
        .and_then(|binder| binder.data.as_ref())
    else {
        return false;
    };
    let known = ["SpS", "SpSR", "COF", "COFR", "Dst", "DstR"];
    data.source.scalars.is_empty()
        && data
            .source
            .curves
            .keys()
            .all(|name| known.contains(&name.as_str()))
        && data.source.curve3s.is_empty()
        && data.source.color_curves.is_empty()
}

#[cfg(test)]
mod tests {
    use super::{DiagnosticErrorLog, INITIAL_RETAINED_ENTRIES, RECENT_RING_ENTRIES};

    #[test]
    fn retains_all_entries_within_capacity_without_omission_marker() {
        let mut log = DiagnosticErrorLog::new();
        let cap = INITIAL_RETAINED_ENTRIES + RECENT_RING_ENTRIES;
        for i in 0..cap {
            log.push(format!("err-{i}"));
        }
        let entries = log.snapshot();
        assert_eq!(log.omitted_count(), 0);
        assert_eq!(entries.len(), cap);
        assert_eq!(entries[0], "err-0");
        assert_eq!(entries[cap - 1], format!("err-{}", cap - 1));
    }

    #[test]
    fn preserves_initial_root_cause_errors_after_over_100_subsequent_errors() {
        let mut log = DiagnosticErrorLog::new();
        log.push("CreateShaderModule failed: fwidth in non-uniform control flow".into());
        for i in 1..150 {
            log.push(format!("SetPipeline invalid frame error #{i}"));
        }

        let entries = log.snapshot();
        let expected_omitted = 150 - INITIAL_RETAINED_ENTRIES - RECENT_RING_ENTRIES;
        assert_eq!(log.omitted_count(), expected_omitted);
        // First 16 initial entries are preserved verbatim in order.
        assert_eq!(
            entries[0],
            "CreateShaderModule failed: fwidth in non-uniform control flow"
        );
        for i in 1..INITIAL_RETAINED_ENTRIES {
            assert_eq!(entries[i], format!("SetPipeline invalid frame error #{i}"));
        }
        // Boundary summary sits between initial and recent sections.
        assert!(
            entries[INITIAL_RETAINED_ENTRIES].contains(&format!("{expected_omitted} omitted")),
            "expected omitted count marker, got: {}",
            entries[INITIAL_RETAINED_ENTRIES]
        );
        // Latest 48 entries are preserved in order at the tail.
        let tail = &entries[INITIAL_RETAINED_ENTRIES + 1..];
        assert_eq!(tail.len(), RECENT_RING_ENTRIES);
        assert_eq!(
            tail[0],
            format!(
                "SetPipeline invalid frame error #{}",
                150 - RECENT_RING_ENTRIES
            )
        );
        assert_eq!(tail[RECENT_RING_ENTRIES - 1], "SetPipeline invalid frame error #149");
    }
}
