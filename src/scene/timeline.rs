//! Action preview: one independent AVFX Document per reachable C012 occurrence.
//! The offline importer uses `icexiv_data::tmb`; the pinned playback library is
//! a different revision. Only decoded command records cross that boundary.
pub mod visual;
pub mod script;
pub mod weapon;
mod condition;
pub(crate) mod surfaces;
pub use condition::ConditionInputs;
mod controller;
mod directional_goal;
pub(super) mod ground;
use anyhow::{Context, Result, ensure};
use crate::assets::{
    AvfxFile, VfxDamageCircleModel, VfxDamageCircleSource, VfxBinderMatrix, VfxBinderObjectSnapshot, VfxBinderTargetObjectSnapshot,
    VfxBinderTargetSnapshot, VfxDrawModel, VfxMeshInstance, VfxPlayback, VfxQuad, VfxWeaponTrailPoints,
};
pub use controller::{ControllerInput, ControllerPhase, ControllerStatus};
pub use directional_goal::{DirectionalGoalFrame, DirectionalQuery};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(test)]
mod endpoints_tests;

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Hash)]
pub struct BindTarget {
    pub origin: i8,
    pub kind: i8,
    pub id: i16,
}

#[derive(Debug, Deserialize)]
pub struct Link {
    pub tmb: String,
    pub actor: u16,
    pub track: u16,
    pub command: u16,
    pub actor_start: i16,
    pub track_start: i16,
    pub start: i16,
    pub duration: i32,
    pub ability_delay: i32,
    /// None = no pointer. Each tuple is opcode, integer operand, float operand bits.
    pub conditions: Option<Vec<[u32; 3]>>,
}
/// Common C002/C010/C012 preview policy. Windows are in raw timeline units;
/// playback starts from age zero at the clipped lower bound.
fn window(
    chain: &[Link],
    enabled: &[(String, u16)],
    inputs: Option<&ConditionInputs>,
) -> Result<Option<(i64, i64)>> {
    ensure!(!chain.is_empty() && chain.len() <= 32, "invalid C002 chain");
    let (mut origin, mut lo, mut hi) = (0i64, 0, i64::MAX);
    for l in chain {
        if let Some(script) = l.conditions.as_ref().filter(|s| !s.is_empty()) {
            if let Some(inputs) = inputs.filter(|_| enabled.is_empty()) {
                if !inputs
                    .evaluate(&l.tmb, l.actor, script)
                    .map_err(|e| anyhow::anyhow!("{} track {}: {e}", l.tmb, l.track))?
                {
                    return Ok(None);
                }
            } else {
                ensure!(
                    enabled.iter().any(|(p, id)| p == &l.tmb && *id == l.track),
                    "{} track {} not activated",
                    l.tmb,
                    l.track
                );
            }
        }
        ensure!(
            l.duration > 0 && l.ability_delay == 0,
            "unsupported duration/ability delay"
        );
        origin += i64::from(l.actor_start) + i64::from(l.track_start) + i64::from(l.start);
        lo = lo.max(origin);
        hi = hi.min(origin + i64::from(l.duration));
    }
    Ok((lo < hi).then_some((lo, hi)))
}
pub fn prop_windows(chains: Vec<Vec<Link>>, preview: &Preview) -> Result<Vec<Option<[f64; 2]>>> {
    ensure!(
        chains.len() <= 1024 && (1.0..=1000.).contains(&preview.units_per_second),
        "invalid prop count or clock"
    );
    chains
        .iter()
        .map(|c| {
            // A host may intentionally activate one of several conditional tracks.
            if c.iter().any(|l| {
                l.conditions.as_ref().is_some_and(|v| !v.is_empty())
                    && (preview.condition_inputs.is_none() || !preview.enabled_tracks.is_empty())
                    && !preview
                        .enabled_tracks
                        .iter()
                        .any(|(path, id)| *path == l.tmb && *id == l.track)
            }) {
                return Ok(None);
            }
            Ok(window(
                c,
                &preview.enabled_tracks,
                preview.condition_inputs.as_ref(),
            )?
            .map(|(lo, hi)| {
                [
                    lo as f64 / preview.units_per_second,
                    hi as f64 / preview.units_per_second,
                ]
            }))
        })
        .collect()
}
#[derive(Deserialize)]
pub struct NamedClip {
    pub chain: Vec<Link>,
    pub name: String,
}
#[derive(serde::Serialize)]
pub struct ClipWindow {
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub occurrence: usize,
}
/// One selected normal PAP pose layer. Overlap is ambiguous; the host must
/// select its actor/tracks explicitly rather than guessing a blend/priority.
pub fn clip_windows(
    clips: Vec<NamedClip>,
    preview: &Preview,
) -> Result<(Vec<ClipWindow>, Vec<String>)> {
    let (times, notes) = reachable_clip_windows(clips.iter(), preview)?;
    for (i, pair) in times.windows(2).enumerate() {
        ensure!(
            pair[0].end <= pair[1].start
                || (preview.crossfade_clips
                    && pair[0].start < pair[1].start
                    && pair[0].end < pair[1].end
                    && (i == 0 || times[i - 1].end <= pair[1].start)),
            "overlapping C010 occurrences {} and {}; select one pose layer",
            pair[0].occurrence,
            pair[1].occurrence
        );
    }
    Ok((times, notes))
}

/// Reachable C010 occurrences in start order, preserving command-list order at ties.
/// Additive face tracks share these gates but do not consume a body pose slot.
pub fn reachable_clip_windows<'a>(
    clips: impl ExactSizeIterator<Item = &'a NamedClip>,
    preview: &Preview,
) -> Result<(Vec<ClipWindow>, Vec<String>)> {
    ensure!(
        (1.0..=1000.).contains(&preview.units_per_second) && clips.len() <= 1024,
        "invalid C010 preview clock or count"
    );
    let (mut times, mut notes) = (vec![], vec![]);
    for (occurrence, c) in clips.enumerate() {
        match window(
            &c.chain,
            &preview.enabled_tracks,
            preview.condition_inputs.as_ref(),
        ) {
            Ok(Some((lo, hi))) => times.push(ClipWindow {
                name: c.name.clone(),
                start: lo as f64 / preview.units_per_second,
                end: hi as f64 / preview.units_per_second,
                occurrence,
            }),
            Ok(None) => (),
            Err(e) => notes.push(format!("C010 {occurrence} ({}): {e}", c.name)),
        }
    }
    times.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok((times, notes))
}
#[derive(Debug, Deserialize)]
pub struct Event {
    /// Outer C002 calls, followed by the C012. Repeated occurrences are distinct.
    pub chain: Vec<Link>,
    pub avfx: String,
    pub targets: [BindTarget; 2],
    pub scale: [f32; 3],
    pub rotation_radians: [f32; 3],
    pub position: [f32; 3],
    pub color: [f32; 4],
    pub visibility: u32,
}
impl Event {
    /// Affine matrix in the C012 creation packet, before external host placement.
    /// See tools/c012-evidence.md. Columns are X/Y/Z, translation is unrotated.
    pub fn command_matrix(&self) -> VfxBinderMatrix {
        let [x, y, z] = self.rotation_radians;
        let q = glam::Quat::from_rotation_z(z)
            * glam::Quat::from_rotation_y(y)
            * glam::Quat::from_rotation_x(x);
        VfxBinderObjectSnapshot {
            logical_position: None,
            position: self.position,
            quaternion: q.to_array(),
            scale: self.scale,
        }
        .matrix()
    }
}
#[derive(Deserialize)]
pub struct Binding {
    pub target: BindTarget,
    /// Game-object position in the action listener's logical-position mode.
    #[serde(default)]
    pub logical_position: Option<[f32; 3]>,
    /// Caller-resolved world position of this exact caster/target part and ID.
    pub position: [f32; 3],
    #[serde(default = "identity_quaternion")]
    pub quaternion: [f32; 4],
    #[serde(default = "unit_scale")]
    pub scale: [f32; 3],
    /// Resolved AVFX ElementId matrices on this object, in world coordinates.
    /// These IDs are a different namespace from the C012 target's signed ID.
    #[serde(default)]
    pub elements: Vec<Element>,
}
#[derive(Deserialize)]
pub struct Element {
    pub id: u32,
    pub basis: [[f32; 3]; 3],
    pub position: [f32; 3],
}
struct Host {
    damage_circle: Option<Arc<VfxDamageCircleModel>>,
    weapon_trails: VfxWeaponTrailPoints,
    selector: BindTarget,
    object: VfxBinderObjectSnapshot,
    elements: Arc<[VfxBinderTargetSnapshot]>,
    second: Arc<VfxBinderTargetObjectSnapshot>,
}
impl Binding {
    fn snapshot(self) -> Result<VfxBinderTargetObjectSnapshot> {
        let object = VfxBinderObjectSnapshot {
            logical_position: self.logical_position,
            position: self.position,
            quaternion: self.quaternion,
            scale: self.scale,
        };
        object.validate().map_err(anyhow::Error::msg)?;
        let mut ids = std::collections::HashSet::new();
        let targets = self
            .elements
            .into_iter()
            .map(|e| {
                ensure!(
                    ids.insert(e.id)
                        && e.basis
                            .into_iter()
                            .flatten()
                            .chain(e.position)
                            .all(f32::is_finite),
                    "invalid or duplicate ElementId"
                );
                Ok(VfxBinderTargetSnapshot {
                    id: e.id,
                    matrix: VfxBinderMatrix {
                        basis: e.basis,
                        position: e.position,
                    },
                })
            })
            .collect::<Result<_>>()?;
        Ok(VfxBinderTargetObjectSnapshot {
            object: Some(object),
            targets,
            vfx_scale: 1.,
        })
    }
}
fn identity_quaternion() -> [f32; 4] {
    [0., 0., 0., 1.]
}
fn unit_scale() -> [f32; 3] {
    [1.; 3]
}
#[derive(Deserialize)]
pub struct Preview {
    #[serde(default, rename="visualCommands")]
    pub visual_commands: Vec<visual::VisualCommand>,
    #[serde(default)]
    pub controllers: Vec<ControllerInput>,
    /// Preview policy, not an inferred client clock.
    pub units_per_second: f64,
    /// Total action duration supplied by the host. Persistent AVFX documents
    /// live until this boundary instead of the shorter C012 command window.
    #[serde(default, rename = "actionEnd")]
    pub action_end: Option<f64>,
    /// Half-open loop phase `[start, end]` in seconds. Infinite AVFX commands
    /// inside this range are retriggered at their authored command interval.
    #[serde(default, rename = "loopRange")]
    pub loop_range: Option<[f64; 2]>,
    /// Host-selected normal-pose transition across the intersection of two
    /// consecutive C010 windows. Nested and triple overlaps remain ambiguous.
    #[serde(default)]
    pub crossfade_clips: bool,
    pub bindings: Vec<Binding>,
    /// Host-evaluated true tracks, keyed by logical TMB path and track ID.
    #[serde(default)]
    pub enabled_tracks: Vec<(String, u16)>,
    /// Opt into native integer expression evaluation at preview admission.
    /// A nonempty explicit track list remains authoritative.
    #[serde(default)]
    pub condition_inputs: Option<ConditionInputs>,
    /// Final Document affine matrix and independent scale supplied by the host.
    /// Keyed by C012 occurrence, never by AVFX path.
    #[serde(default)]
    pub command_frames: Vec<CommandFrame>,
    #[serde(default)]
    pub directional_goals: Vec<DirectionalGoalFrame>,
    /// Double-sided world collision surfaces used by FitGround binders.
    #[serde(default)]
    pub ground_triangles: Vec<[[f32; 3]; 3]>,
    /// Scratch slot images for individual C012 occurrences.
    #[serde(default)]
    pub simple_slot_captures: HashMap<usize, crate::assets::VfxSimpleSlotCaptures>,
}
#[derive(Deserialize)]
pub struct CommandFrame {
    pub occurrence: usize,
    pub basis: [[f32; 3]; 3],
    pub position: [f32; 3],
    pub scale: [f32; 3],
}
struct Cue {
    target_count: usize,
    simple_slot_captures: Option<Arc<crate::assets::VfxSimpleSlotCaptures>>,
    aura_particles: Vec<usize>,
    aura_slots: [u8; 2],
    surface_generation: [u32; 2],
    summons: [Vec<SummonWindow>; 2],
    document_color: [f32; 4],
    directional_goal: Option<(usize, Option<VfxBinderMatrix>)>,
    start: f64,
    end: f64,
    repeat_interval: Option<f64>,
    repeat_until: f64,
    persistent_loop: bool,
    asset: usize,
    hosts: [usize; 2],
    event: usize,
    document: VfxBinderMatrix,
    document_scale: Option<[f32; 3]>,
}
struct SummonWindow {
    interval: [f64; 2],
    compatible: bool,
}

fn model_skin_target_input(slots: u8, summon: Option<usize>, generation: u32) -> crate::assets::VfxModelSkinTargetInput {
    use crate::assets::{VfxModelSkinTargetInput, VfxModelSkinCharacterTargets, VfxModelSkinSurface};
    VfxModelSkinTargetInput {
        listener_present: true,
        character: (slots != 0).then(|| VfxModelSkinCharacterTargets {
            generation,
            surfaces: std::array::from_fn(|i| (slots & (1 << i) != 0)
                .then_some(VfxModelSkinSurface { identity: if i == 3 { 8 + summon.unwrap_or_default() as u64 } else { 1 << i }, type_code: 3 })),
        }),
        ..Default::default()
    }
}

impl Cue {
    fn targets<'a, T>(&self, target: &'a T) -> &'a [T] {
        &std::slice::from_ref(target)[..self.target_count]
    }


    fn active_summon(&self, endpoint: usize, time: f64) -> Option<usize> {
        self.summons[endpoint].iter().rposition(|s| s.interval[0] <= time && time < s.interval[1])
    }

    fn surface_input(&self, endpoint: usize, time: f64) -> crate::assets::VfxModelSkinTargetInput {
        let active = self.active_summon(endpoint, time)
            .filter(|&i| self.summons[endpoint][i].compatible);
        let slots = self.aura_slots[endpoint] & !8 | if active.is_some() { 8 } else { 0 };
        model_skin_target_input(slots, active, self.surface_generation[endpoint])
    }


    fn damage_circle_sources(&self, first: &Host, second: &Host) -> (Option<VfxDamageCircleSource>, Option<VfxDamageCircleSource>) {
        let caster = first.damage_circle.clone().map(VfxDamageCircleSource::Model);
        let target = match self.directional_goal {
            Some((_, frame)) => Some(VfxDamageCircleSource::Resolved(frame)),
            None => second.damage_circle.clone().map(VfxDamageCircleSource::Model),
        };
        (caster, target)
    }
}

fn avfx_has_infinite_timeline(file: &AvfxFile) -> bool {
    file.timelines.iter().any(|timeline| {
        timeline
            .items
            .iter()
            .any(|item| item.enabled && item.end_time < 0)
    })
}

fn cue_lifetime(
    infinite: bool,
    command_start: f64,
    command_end: f64,
    action_end: Option<f64>,
    loop_range: Option<[f64; 2]>,
) -> (f64, bool) {
    let persistent_loop = infinite
        && loop_range.is_some_and(|[start, end]| command_start >= start && command_start < end);
    let end = if persistent_loop {
        f64::INFINITY
    } else if infinite {
        action_end
            .filter(|end| end.is_finite() && *end > command_end)
            .unwrap_or(command_end)
    } else {
        command_end
    };
    (end, persistent_loop)
}

struct Asset {
    uses_weapon_trails: bool,
    aura_textures: Option<Vec<Option<crate::assets::VfxTextureRgba>>>,
    revised_rgb: [f32; 3],
    uses_damage_circle: bool,
    file: AvfxFile,
    materials: crate::render::ParticleMaterials,
    texture_base: i32,
    model_base: usize,
}
struct Live {
    document: crate::render::model::document::ActiveDocument,
    detached_at: Option<f64>,
    wait_for_tail: bool,
    cue: usize,
    playback: VfxPlayback,
    caster: Arc<[VfxBinderTargetSnapshot]>,
    caster_object: VfxBinderObjectSnapshot,
    target: Arc<VfxBinderTargetObjectSnapshot>,
    age: f32,
    next_repeat: f64,
    repeat_offset: f64,
}
pub struct ActionPlayer {
    script: script::Script,
    script_actor: Option<u16>,
    script_rate: f64,
    sound_cursor: usize,
    visuals: visual::VisualTrack,
    visual_loop: Option<[f64; 2]>,
    visuals_ended: bool,
    summon_transitions: Vec<f64>,
    controllers: controller::Controllers,
    pub(crate) environment: crate::scene::particles::ParticleEnvironment,
    hosts: Vec<Host>,
    ground: Arc<ground::Ground>,
    view: Option<crate::assets::VfxCameraViewSnapshot>,
    pub events: Vec<Event>,
    cues: Vec<Cue>,
    assets: Vec<Asset>,
    live: Vec<Live>,
    disabled_occurrences: std::collections::HashSet<usize>,
    next: usize,
    time: f64,
    pub diagnostics: Vec<String>,
    initial_diagnostics: usize,
}
pub struct DrawAssets {
    pub textures: Vec<Option<crate::render::VfxTextureInput>>,
    pub models: Vec<VfxDrawModel>,
}
impl ActionPlayer {
    /// C049 groups its caster and optional extra target independently.
    pub(super) fn omit_secondary_target(&mut self) {
        for cue in &mut self.cues { cue.target_count = 0; }
    }

    pub(super) fn attach_scene_ground(
        &mut self,
        scene: &Arc<ground::SceneGround>,
        owner: super::runtime::InstanceId,
    ) {
        if self.assets.iter().any(|a| a.file.uses_scene_collision()) {
            Arc::make_mut(&mut self.ground).scene = Some(scene.excluding(owner));
        }
    }

    pub(crate) fn has_binding(&self, target: BindTarget) -> bool {
        self.hosts.iter().any(|h| h.selector == target)
    }
    /// Preview policy: additive local starts, half-open command windows clipped
    /// by C002 ancestors. Nonpositive durations and ability delays are unresolved.
    pub fn load(
        events: Vec<Event>,
        config: Preview,
        read: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<(Self, DrawAssets)> {
        struct Reader<F>(F);
        impl<F: FnMut(&str) -> Result<Vec<u8>>> crate::assets::Resource for Reader<F> {
            fn read(&mut self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
                (self.0)(path).map_err(|e| crate::assets::ResourceError::Other(format!("{e:#}")))
            }

            fn exists(&mut self, path: &str) -> bool { (self.0)(path).is_ok() }
        }
        crate::assets::resource::block_on_ready(Self::load_async(
            events, config, &crate::assets::SyncResource::new(Reader(read)),
        ))
    }

    pub async fn load_async(
        events: Vec<Event>,
        mut config: Preview,
        source: &impl crate::assets::AsyncResource,
    ) -> Result<(Self, DrawAssets)> {
        ensure!(
            config.units_per_second.is_finite() && (1.0..=1000.).contains(&config.units_per_second),
            "preview clock must be 1..=1000 units/s"
        );
        if let Some([start, end]) = config.loop_range {
            ensure!(
                start.is_finite() && end.is_finite() && start >= 0.0 && end > start,
                "invalid preview loop range"
            );
        }
        ensure!(events.len() <= 1024, "timeline event budget");
        let commands = std::mem::take(&mut config.visual_commands);
        let visuals = visual::VisualTrack::new(commands, &config)?;
        let mut captures = config.simple_slot_captures;
        ensure!(
            captures.keys().all(|&i| i < events.len()),
            "unknown C012 occurrence in Smpl captures"
        );
        let ground = Arc::new(ground::Ground::new(config.ground_triangles)?);
        let mut controllers = controller::Controllers::new(&events, config.controllers)?;
        let mut frames = HashMap::new();
        for f in config.command_frames {
            ensure!(
                f.occurrence < events.len()
                    && f.basis
                        .into_iter()
                        .flatten()
                        .chain(f.position)
                        .chain(f.scale)
                        .all(f32::is_finite),
                "invalid C012 command frame"
            );
            ensure!(
                frames
                    .insert(
                        f.occurrence,
                        (
                            VfxBinderMatrix {
                                basis: f.basis,
                                position: f.position
                            },
                            f.scale
                        )
                    )
                    .is_none(),
                "duplicate C012 command frame"
            );
        }
        let mut bindings = HashMap::new();
        let mut hosts = vec![];
        for binding in config.bindings {
            let selector = binding.target;
            let second = Arc::new(binding.snapshot()?);
            ensure!(
                bindings.insert(selector, hosts.len()).is_none(),
                "duplicate C012 binding"
            );
            hosts.push(Host {
                damage_circle: None,
                weapon_trails: [None; 2],
                selector,
                object: second.object.unwrap(),
                elements: second.targets.clone().into(),
                second,
            });
        }
        let mut draw = DrawAssets {
            textures: vec![],
            models: vec![],
        };
        let mut directional = HashMap::new();
        for goal in config.directional_goals {
            ensure!(
                goal.occurrence < events.len()
                    && directional
                        .insert(goal.occurrence, (goal.binder, goal.resolved()?))
                        .is_none(),
                "invalid or duplicate directional goal occurrence"
            );
        }
        let mut by_path = HashMap::new();
        let mut assets = Vec::new();
        let mut cues = Vec::new();
        let mut diagnostics = Vec::new();
        for (event, e) in events.iter().enumerate() {
            ensure!(
                !e.chain.is_empty() && e.chain.len() <= 32,
                "invalid C002 chain"
            );
            let (lower, upper) = match window(
                &e.chain,
                &config.enabled_tracks,
                config.condition_inputs.as_ref(),
            ) {
                Ok(Some(w)) => w,
                Ok(None) => continue,
                Err(reason) => {
                    diagnostics.push(format!("occurrence {event}: {reason}"));
                    continue;
                }
            };
            if e.visibility & !7 != 0 {
                diagnostics.push(format!(
                    "occurrence {event}: unknown C012 controller flags {:#x}",
                    e.visibility
                ));
                continue;
            }
            let [Some(a), Some(b)] = e.targets.map(|t| bindings.get(&t).copied()) else {
                diagnostics.push(format!(
                    "occurrence {event}: unresolved C012 endpoints {:?}",
                    e.targets
                ));
                continue;
            };
            let host = hosts[a].object.matrix();
            let document = if let Some((m, _)) = frames.get(&event) {
                *m
            } else if e.scale == [1.; 3] && e.position == [0.; 3] && e.rotation_radians == [0.; 3] {
                host
            } else if host == VfxBinderObjectSnapshot::IDENTITY.matrix() {
                let m = e.command_matrix();
                ensure!(
                    m.basis
                        .into_iter()
                        .flatten()
                        .chain(m.position)
                        .all(f32::is_finite),
                    "invalid C012 command matrix"
                );
                m
            } else {
                diagnostics.push(format!("occurrence {event}: nondefault C012 TRS with nonidentity host placement requires a resolved command frame"));
                continue;
            };
            let asset = if let Some(&i) = by_path.get(&e.avfx) {
                i
            } else {
                let mut file = AvfxFile::parse(&source.read(&e.avfx).await?).with_context(|| e.avfx.clone())?;
                super::diagnostics::retain_scene_gaps(&mut file);
                diagnostics.extend(
                    file.warnings
                        .iter()
                        .map(|w| format!("{}: {}", e.avfx, crate::scene::scene_note(w))),
                );
                for (i, binder) in file
                    .binders
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b.binder_type, 1 | 4))
                {
                    for (end, p) in [
                        ("start", &binder.properties_start),
                        ("goal", &binder.properties_goal),
                    ] {
                        if let Some(p) = p
                            && !matches!(p.bind_target_point_type, 0..=3)
                        {
                            diagnostics.push(format!("{}: Linear binder {i} {end} BPTP={} is not supported by staged target queries (Origin=0, FitGround=1, DamageCircle=2, ElementId=3)",e.avfx,p.bind_target_point_type));
                        }
                    }
                }
                crate::scene::particles::prepare_forward_depth(&mut file);
                let materials = crate::render::ParticleMaterials::prepare(&file);
                // Both staged and fallback samplers multiply this into particle
                // colors. Action draws supply it in the Document PS constant.
                let revised_rgb = std::mem::replace(&mut file.global.revised_color, [1.; 3]);
                let texture_base = draw.textures.len() as i32;
                let model_base = draw.models.len();
                let mut aura_textures = file.particles.iter().any(|p| matches!(p.data, crate::assets::AvfxParticleData::ModelSkin(_) | crate::assets::AvfxParticleData::Dissolve(_))).then(Vec::new);
                let requests: Vec<_> = file.texture_paths.iter().map(crate::assets::AssetRequest::optional).collect();
                for (path, result) in file.texture_paths.iter().zip(source.read_batch(&requests).await) {
                    let texture = result.ok().and_then(|response| response.into_bytes())
                        .and_then(|bytes| crate::assets::decode_atex_rgba(&bytes));
                    if texture.is_none() {
                        diagnostics.push(format!("missing or invalid texture: {path}"));
                    }
                    draw.textures.push(texture.as_ref().map(Into::into));
                    if let Some(textures) = &mut aura_textures { textures.push(texture); }
                }
                draw.models.extend(
                    file.models
                        .iter()
                        .map(|m| m.draw.clone().unwrap_or_default()),
                );
                let i = assets.len();
                let uses_weapon_trails = file.particles.iter().any(|particle|
                    matches!(&particle.data, crate::assets::AvfxParticleData::Polyline(data) if data.bind_weapon));
                assets.push(Asset {
                    uses_weapon_trails,
                    aura_textures,
                    revised_rgb,
                    uses_damage_circle: file.binders.iter().any(|b| [&b.properties_start,&b.properties_goal].into_iter().flatten().any(|p| p.bind_target_point_type == 2)),
                    file,
                    materials,
                    texture_base,
                    model_base,
                });
                by_path.insert(e.avfx.clone(), i);
                i
            };
            let goal = directional.remove(&event);
            let asset_ref = &assets[asset];
            let simple_slot_captures = captures.remove(&event).map(Arc::new);
            if let Some(input) = &simple_slot_captures {
                input.validate(&asset_ref.file).map_err(anyhow::Error::msg)?;
            }
            if let Some((index, _)) = goal {
                ensure!(directional_goal::targets_directional_point(&asset_ref.file, index) && e.targets[1].id == -1,
                    "directional goal does not match the unoverridden target query");
            }
            let [r, g, blue, alpha] = e.color;
            let [rr, rg, rb] = asset_ref.revised_rgb;
            let document_color = [rr * r, rg * g, rb * blue, alpha];
            ensure!(
                document_color.into_iter().all(f32::is_finite),
                "occurrence {event}: nonfinite Document color"
            );
            let command_start = lower as f64 / config.units_per_second;
            let command_end = upper as f64 / config.units_per_second;
            let infinite = avfx_has_infinite_timeline(&asset_ref.file);
            // The command window owns birth, not the lifetime of an infinite
            // Document. Persistent loops keep it alive until end_commands().
            let (end, persistent_loop) =
                cue_lifetime(
                    infinite,
                    command_start,
                    command_end,
                    config.action_end,
                    config.loop_range,
                );
            // Infinite AVFX already advances its own Document age. Rebuilding
            // it at the C012 command interval created visible empty frames.
            let (repeat_interval, repeat_until) = (None, command_end);
            cues.push(Cue {
                target_count: 1,
                simple_slot_captures,
                aura_particles: vec![],
                aura_slots: [0; 2],
                surface_generation: [1; 2],
                summons: Default::default(),
                document_color,
                directional_goal: goal,
                asset,
                hosts: [a, b],
                start: command_start,
                end,
                repeat_interval,
                repeat_until,
                persistent_loop,
                event,
                document,
                document_scale: frames.get(&event).map(|f| f.1),
            });
        }
        cues.sort_by(|a, b| a.start.total_cmp(&b.start));
        controllers.plan(&cues);
        Ok((
            Self {
                visual_loop: config.loop_range,
                script: Default::default(),
                script_actor: None,
                script_rate: config.units_per_second,
                sound_cursor: 0,
                visuals,
                visuals_ended: false,
                summon_transitions: Vec::new(),
                controllers,
                environment: Default::default(),
                hosts,
                ground,
                view: None,
                events,
                cues,
                assets,
                live: vec![],
                disabled_occurrences: Default::default(),
                next: 0,
                time: 0.,
                initial_diagnostics: diagnostics.len(),
                diagnostics,
            },
            draw,
        ))
    }
    pub(in crate::scene) fn add_load_diagnostics(&mut self, notes: impl Iterator<Item = String>) {
        for note in notes {
            if !self.diagnostics[..self.initial_diagnostics].contains(&note) {
                self.diagnostics.insert(self.initial_diagnostics, note);
                self.initial_diagnostics += 1;
            }
        }
    }

    /// True when an infinite Document must survive ordinary skeletal loops.
    pub fn has_persistent_loop(&self) -> bool {
        self.cues.iter().any(|cue| cue.persistent_loop)
    }

    pub fn reset(&mut self) {
        self.visuals_ended = false;
        self.sound_cursor = 0;
        self.controllers.reset();
        self.live.clear();
        self.environment.reset();
        self.next = 0;
        self.time = 0.;
        self.diagnostics.truncate(self.initial_diagnostics);
    }
    pub(crate) fn uses_damage_circle(&self) -> bool {
        self.assets.iter().any(|asset| asset.uses_damage_circle)
    }

    /// Supply a posed draw object for native C012 damage-point queries. None
    /// removes a previously supplied model before the next positive update.
    pub fn set_damage_circle_model(&mut self, target: BindTarget, model: Option<VfxDamageCircleModel>) -> Result<()> {
        let host = self.hosts.iter_mut().find(|host| host.selector == target).context("unknown C012 damage-circle endpoint")?;
        if let Some(model) = &model { model.validate().map_err(anyhow::Error::msg)?; }
        host.damage_circle = model.map(Arc::new);
        Ok(())
    }

    pub(crate) fn uses_weapon_trails(&self) -> bool {
        self.assets.iter().any(|asset| asset.uses_weapon_trails)
    }

    pub(crate) fn host_selectors(&self) -> impl Iterator<Item = BindTarget> + '_ {
        self.hosts.iter().map(|host| host.selector)
    }

    /// Publish the main- and off-hand ElementId cross-sections of this C012
    /// endpoint's character. Positions use the same world space as its binders.
    pub fn set_weapon_trail_points(&mut self, target: BindTarget, points: VfxWeaponTrailPoints) -> Result<()> {
        let host = self.hosts.iter_mut().find(|host| host.selector == target)
            .context("unknown C012 weapon trail endpoint")?;
        ensure!(points.iter().flatten().flatten().flatten().all(|value| value.is_finite()),
            "nonfinite C012 weapon trail endpoint");
        host.weapon_trails = points;
        Ok(())
    }

    /// World-space camera shared by action Documents. Install before birth so
    /// a Camera binder never has to reconstruct its constructor cache.
    pub fn set_camera_view(&mut self, view: crate::assets::VfxCameraViewSnapshot) -> Result<()> {
        view.validate().map_err(anyhow::Error::msg)?;
        ensure!(
            self.view.is_some() || self.live.is_empty(),
            "supply initial action camera before Document birth"
        );
        self.view = Some(view);
        Ok(())
    }
    /// Replace the first binding's resolved AVFX ElementId provider. Newborns
    /// and supported live binder roots see it at the next simulation input.
    pub fn set_caster_elements(
        &mut self,
        target: BindTarget,
        elements: Vec<VfxBinderTargetSnapshot>,
    ) -> Result<()> {
        let index = self
            .hosts
            .iter()
            .position(|h| h.selector == target)
            .context("unknown C012 endpoint")?;
        let mut ids = std::collections::HashSet::new();
        ensure!(
            elements.iter().all(|e| ids.insert(e.id)
                && e.matrix
                    .basis
                    .into_iter()
                    .flatten()
                    .chain(e.matrix.position)
                    .all(f32::is_finite)),
            "invalid or duplicate ElementId"
        );
        let host = &mut self.hosts[index];
        if *host.elements != elements {
            host.elements = elements.into();
        }
        Ok(())
    }
    /// Replace both uses of the selector from the same sampled entity frame.
    pub(crate) fn set_scene_endpoint(
        &mut self,
        target: BindTarget,
        m: glam::Mat4,
        elements: Vec<VfxBinderTargetSnapshot>,
    ) -> Result<()> {
        let (scale, rotation, position) = m.to_scale_rotation_translation();
        let object = VfxBinderObjectSnapshot {
            logical_position: None,
            scale: scale.into(),
            quaternion: rotation.to_array(),
            position: position.into(),
        };
        object.validate().map_err(anyhow::Error::msg)?;
        self.set_caster_elements(target, elements)?;
        let host = self
            .hosts
            .iter_mut()
            .find(|h| h.selector == target)
            .unwrap();
        // Scene animation owns the draw pose. The host may have supplied a
        // distinct logical position independently for either endpoint.
        host.object = VfxBinderObjectSnapshot {logical_position: host.object.logical_position, ..object};
        let next = VfxBinderTargetObjectSnapshot {
            object: Some(VfxBinderObjectSnapshot {
                logical_position: host.second.object.and_then(|o| o.logical_position), ..object
            }),
            targets: host.elements.to_vec(),
            vfx_scale: 1.,
        };
        if *host.second != next {
            host.second = Arc::new(next);
        }
        Ok(())
    }
    /// Queue one complete world-space second endpoint (object plus ElementIds).
    /// New documents use it at birth; a live document installs the latest
    /// snapshot before its next positive input. It does not move the caster.
    pub fn set_target_binding(&mut self, binding: Binding) -> Result<()> {
        let index = self
            .hosts
            .iter()
            .position(|h| h.selector == binding.target)
            .context("unknown C012 endpoint")?;
        ensure!(
            self.cues.iter().any(|c| c.hosts[1] == index),
            "selector is not an active-plan C012 second endpoint"
        );
        let snapshot = binding.snapshot()?;
        if *self.hosts[index].second != snapshot {
            self.hosts[index].second = Arc::new(snapshot);
        }
        Ok(())
    }
    pub fn active_occurrences(&self) -> impl Iterator<Item = usize> + '_ {
        self.live
            .iter()
            .filter(|l| l.detached_at.is_none())
            .map(|l| self.cues[l.cue].event)
    }
    pub fn set_controller_input(&mut self, input: ControllerInput) -> Result<()> {
        self.controllers.set(input)
    }
    pub fn controller_status(&self, occurrence: usize) -> Option<ControllerStatus> {
        self.controllers.state.get(occurrence).copied()
    }
    /// Graceful command teardown. External Documents may still sample/advance;
    /// `finished()` includes their eventual manager release. Dropping this
    /// player instead disposes the whole preview, including its manager.
    pub fn end_commands(&mut self) {
        self.visuals_ended = true;
        for c in &self.cues[self.next..] {
            self.controllers.state[c.event].phase = ControllerPhase::Skipped;
        }
        self.next = self.cues.len();
        self.controllers.sweep(
            &mut self.live,
            &self.cues,
            &self.assets,
            self.time,
            controller::Boundary::EndCommands,
            &mut self.diagnostics,
        );
    }
    /// Refresh the same successful directional query. For initialization, pass
    /// `Preview::directional_goals`; an already-born fallback is never rebuilt.
    pub fn set_directional_goal(&mut self, frame: DirectionalGoalFrame) -> Result<()> {
        let goal = frame.resolved()?;
        let cue = self
            .cues
            .iter_mut()
            .find(|c| c.event == frame.occurrence)
            .context("unknown directional goal occurrence")?;
        let current = cue
            .directional_goal
            .as_mut()
            .context("directional goal must be provided before playback")?;
        ensure!(current.0 == frame.binder, "directional goal binder changed");
        current.1 = goal;
        Ok(())
    }
    fn document_mut(&mut self, occurrence: usize) -> Option<&mut VfxPlayback> {
        self.live
            .iter_mut()
            .find(|l| l.detached_at.is_none() && self.cues[l.cue].event == occurrence)
            .map(|l| &mut l.playback)
    }
    /// Apply a host event to this occurrence only, even if another live cue
    /// references the same AVFX. A trigger is 1-based; scheduler is 0-based.
    pub fn trigger(&mut self, occurrence: usize, scheduler: i32, trigger: i32) -> Result<bool> {
        let Some(doc) = self.document_mut(occurrence) else {
            return Ok(false);
        };
        doc.trigger_document(scheduler, trigger)
            .map_err(anyhow::Error::msg)
    }
    /// Fade modes: 0 hold, 1 in, 2 out, 3 out and stop ordinary factories.
    pub fn fade(
        &mut self,
        occurrence: usize,
        scheduler: i32,
        frames: i32,
        mode: u32,
        inhibit_retirement: bool,
    ) -> Result<bool> {
        ensure!(frames >= 0 && mode < 4, "invalid scheduler fade");
        let Some(doc) = self.document_mut(occurrence) else {
            return Ok(false);
        };
        doc.configure_scheduler_fade(scheduler, frames, mode, inhibit_retirement)
            .map_err(anyhow::Error::msg)
    }
    pub fn set_occurrence_enabled(&mut self, occurrence: usize, enabled: bool) {
        if enabled {
            self.disabled_occurrences.remove(&occurrence);
        } else {
            self.disabled_occurrences.insert(occurrence);
        }
    }
    // Persistent AVFX retains its monotonic clock while the visual track wraps.
    fn visual_time(&self, t: f64) -> f64 {
        if let Some([start, end]) = self.visual_loop
            && t >= end
        {
            start + (t - start).rem_euclid(end - start)
        } else {
            t
        }
    }
    /// Layout history up to the requested time in the current enclosing scope,
    /// in dispatch order including ties. Hosts reconcile occurrence IDs when
    /// advancing, and rebuild their layout state from this snapshot on seeks.
    pub fn visit_layout_cues(&self, seconds: f64, visit: impl FnMut(visual::LayoutCue)) {
        if !self.visuals_ended {
            self.visuals.visit_layout(self.visual_time(seconds), visit);
        }
    }

    /// Normalized C178 controller progress at absolute action time.
    pub fn facing_progress(&self, seconds: f64) -> Option<f32> {
        if self.visuals_ended {
            return None;
        }
        self.visuals.facing_progress(self.visual_time(seconds))
    }

    /// Evaluate C178 with the host movement controller's start heading and
    /// signed turn in radians. A TMB only stores progress, never either angle.
    pub fn facing_radians(&self, seconds: f64, start: f32, turn: f32) -> Option<f32> {
        let progress = self.facing_progress(seconds)?;
        let angle = start + turn * progress;
        if !angle.is_finite() {
            return None;
        }
        let angle = angle.rem_euclid(std::f32::consts::TAU);
        Some(if angle > std::f32::consts::PI {
            angle - std::f32::consts::TAU
        } else {
            angle
        })
    }

    pub(crate) fn visual_displacement(&self, t: f64) -> f32 {
        if self.visuals_ended {
            0.
        } else {
            self.visuals.displacement(self.visual_time(t))
        }
    }
    pub(crate) fn appearance(&self, t: f64, slot: u32) -> visual::Appearance {
        if self.visuals_ended {
            Default::default()
        } else {
            let mut state = self.visuals.appearance(self.visual_time(t), slot);
            if let Some(actor) = self.script_actor {
                let rgba = self.script.actor_frame(actor, slot, t * self.script_rate).rgba;
                for (value, factor) in state.rgba.iter_mut().zip(rgba) {
                    *value *= factor;
                }
            }
            state
        }
    }
    /// Dispatch the current C031 snapshot to the host, once per active target.
    /// Seek the host weapon/pet clip to the supplied local time on each call.
    pub fn visit_weapon_animations(&self, seconds: f64, visit: impl FnMut(visual::WeaponAnimation)) {
        if !self.visuals_ended {
            self.visuals
                .visit_animations(self.visual_time(seconds), visit);
        }
    }
    pub fn finished(&self) -> bool {
        self.next == self.cues.len()
            && self.live.is_empty()
            && (self.visuals_ended || (self.time >= self.visuals.end
                && self.script.ended(self.time * self.script_rate)))
    }
    /// Monotonic seconds; callers advance at a fixed simulation cadence.
    pub fn advance_to(&mut self, seconds: f64) -> Result<()> {
        ensure!(
            seconds.is_finite() && seconds >= self.time,
            "backward or invalid action clock"
        );
        // A trigger queued at the end of a live external command must never
        // receive time from *before* that boundary, even on a coarse host step.
        while let Some(t) = self
            .live
            .iter()
            .filter(|l| l.detached_at.is_none())
            .map(|l| &self.cues[l.cue])
            .filter(|c| {
                self.events[c.event].visibility & 1 != 0 && c.end > self.time && c.end < seconds
            })
            .map(|c| c.end)
            // A coarse step can cross both birth and cleanup of an external
            // controller. Start it first so its trigger and tail survive.
            .chain(self.cues[self.next..].iter().take_while(|c| c.start < seconds)
                .find(|c| self.events[c.event].visibility & 1 != 0 && c.end <= seconds)
                .map(|c| c.start))
            .chain(self.summon_transitions.get(self.summon_transitions.partition_point(|&t| t <= self.time))
                .copied().filter(|&t| t < seconds))
            .min_by(f64::total_cmp)
        {
            self.advance_slice(t)?;
        }
        self.advance_slice(seconds)
    }
    fn advance_slice(&mut self, seconds: f64) -> Result<()> {
        self.controllers.sweep(
            &mut self.live,
            &self.cues,
            &self.assets,
            seconds,
            controller::Boundary::BeforeStep,
            &mut self.diagnostics,
        );
        while let Some(c) = self.cues.get(self.next).filter(|c| c.start <= seconds) {
            let index = self.next;
            self.next += 1;
            if seconds >= c.end {
                self.controllers.state[c.event].phase = ControllerPhase::Skipped;
                continue;
            }
            if !self.controllers.begin(c.event) {
                continue;
            }
            let [first, second] = c.hosts.map(|i| &self.hosts[i]);
            let asset = &self.assets[c.asset];
            let file = &asset.file;
            let target = &second.second;
            let mut runtime = self
                .environment
                .runtime(file)
                .with_document_matrix(c.document)
                .and_then(|r| {
                    if let Some(s) = c.document_scale {
                        r.with_document_scale(s)
                    } else {
                        Ok(r)
                    }
                })
                .and_then(|r| r.with_binder_object_snapshot(first.object))
                .and_then(|r| r.with_binder_target_snapshot(&first.elements))
                .and_then(|r| r.with_binder_target_objects(c.targets(&**target)))
                .map_err(anyhow::Error::msg)?;
            if let Some(input) = &c.simple_slot_captures {
                runtime = runtime
                    .with_simple_slot_captures(input.clone())
                    .map_err(anyhow::Error::msg)?;
            }
            let event = &self.events[c.event];
            let runtime = runtime.with_binder_listener(crate::assets::VfxBinderListener::Action {
                command_matrix: event.command_matrix(),
                caster_point: event.targets[0].id,
                target_points: c.targets(&event.targets[1].id).to_vec(),
                collision: self.ground.clone(),
            }).map_err(anyhow::Error::msg)?;
            let runtime = if asset.uses_damage_circle {
                let (caster, target) = c.damage_circle_sources(first, second);
                runtime.with_damage_circle_sources(caster, c.targets(&target).to_vec())
            } else {
                runtime
            };
            let runtime = if let Some(view) = self.view {
                // Do not synthesize client Euler fields from a rotated quaternion.
                let runtime = if first.object.quaternion == identity_quaternion() {
                    runtime
                        .with_preview_camera_host_rotation([0.; 3])
                        .map_err(anyhow::Error::msg)?
                } else {
                    runtime
                };
                runtime
                    .with_preview_camera_view(view)
                    .map_err(anyhow::Error::msg)?
            } else {
                runtime
            };
            let mut playback = if c.aura_particles.is_empty() {
                VfxPlayback::new(runtime)
            } else {
                let runtime = runtime
                    .with_client_model_skin_curve_defaults(crate::assets::VfxClientModelSkinCurveDefaults { vector_random_fallback: [0.0; 3] })
                    .with_model_skin_character_list(
                        c.surface_input(0, c.start), c.targets(&c.surface_input(1, c.start)).to_vec(),
                    );
                VfxPlayback::new_with_model_surfaces(runtime, &c.aura_particles)
            };
            if asset.uses_weapon_trails {
                playback.set_weapon_trail_points(first.weapon_trails, c.targets(&second.weapon_trails));
            }
            playback.advance(0.).map_err(anyhow::Error::msg)?;
            self.live.push(Live {
                document: self.environment.streams.register(),
                detached_at: None,
                wait_for_tail: false,
                cue: index,
                playback,
                caster: Arc::clone(&first.elements),
                caster_object: first.object,
                target: Arc::clone(target),
                age: 0.,
                next_repeat: c
                    .repeat_interval
                    .map_or(f64::INFINITY, |interval| c.start + interval),
                repeat_offset: 0.,
            });
        }
        for l in &mut self.live {
            let cue = &self.cues[l.cue];
            if let Some(interval) = cue.repeat_interval {
                while seconds >= l.next_repeat && l.next_repeat < cue.repeat_until {
                    l.playback.reset();
                    l.repeat_offset = l.next_repeat - cue.start;
                    l.next_repeat += interval;
                    l.age = 0.;
                }
            }
            let age = (seconds - cue.start - l.repeat_offset) as f32;
            let [first, second] = cue.hosts.map(|i| &self.hosts[i]);
            if !cue.aura_particles.is_empty() {
                l.playback.set_model_skin_character_list(cue.surface_input(0, seconds), cue.targets(&cue.surface_input(1, seconds)))
                    .map_err(anyhow::Error::msg)?;
            }
            if self.assets[cue.asset].uses_weapon_trails {
                l.playback.set_weapon_trail_points(first.weapon_trails, cue.targets(&second.weapon_trails));
            }
            let object = (l.caster_object != first.object).then_some(first.object);
            let changed = (!Arc::ptr_eq(&l.caster, &first.elements) && l.caster != first.elements)
                .then_some(&*first.elements);
            let target = &second.second;
            if self.assets[cue.asset].uses_damage_circle && age > l.age {
                let (caster, target) = cue.damage_circle_sources(first, second);
                l.playback.set_damage_circle_sources(caster, cue.targets(&target));
            }
            let new_target = cue.target_count != 0 && !Arc::ptr_eq(&l.target, target) && l.target != *target;
            if new_target && age > l.age {
                if let Some(view) = self.view {
                    l.playback.update_scene_camera_view_to(l.age, changed, object, view)
                        .map_err(anyhow::Error::msg)?;
                } else if changed.is_some() || object.is_some() {
                    l.playback.update_preview_binder_sources_to(l.age, changed, object, None)
                        .map_err(anyhow::Error::msg)?;
                }
                l.playback.update_to_with_binder_target_objects(age, cue.targets(&**target))
                    .map_err(anyhow::Error::msg)?;
                l.target = Arc::clone(target);
            } else if let Some(view) = self.view {
                l.playback.update_scene_camera_view_to(age, changed, object, view)
                    .map_err(anyhow::Error::msg)?;
            } else if changed.is_some() || object.is_some() {
                if age == l.age { continue; }
                l.playback.update_to_with_binder_sources(age, changed, object)
                    .map_err(anyhow::Error::msg)?;
            } else {
                l.playback.update_to(age);
            }
            l.caster = Arc::clone(&first.elements);
            l.caster_object = first.object;
            l.age = age;
            if let Some(reason) = l.playback.fallback_reason() {
                let msg = format!("occurrence {}: {reason}", self.cues[l.cue].event);
                if !self.diagnostics.contains(&msg) {
                    self.diagnostics.push(msg);
                }
            }
        }
        self.time = seconds;
        self.controllers.sweep(
            &mut self.live,
            &self.cues,
            &self.assets,
            seconds,
            controller::Boundary::AfterStep,
            &mut self.diagnostics,
        );
        Ok(())
    }
    pub(crate) fn sample_scene_effects(&self, batch: &mut crate::render::VfxParticles, serial_base: usize) {
        for live in &self.live {
            if !self.disabled_occurrences.contains(&self.cues[live.cue].event) {
                batch.append_scene_effects((serial_base + live.cue + 1) as u32, &live.document, &live.playback, [0.;3]);
            }
        }
    }

    /// Geometry and particle colors before fragment-stage Document modulation.
    pub fn sample(&self) -> (Vec<VfxQuad>, Vec<VfxMeshInstance>) {
        let (mut quads, mut meshes) = (vec![], vec![]);
        let mut namespace = crate::scene::particles::PacketNamespace::default();
        self.visit_packets(|_, _, _, definitions, qs, ms, _, _, _| {
            namespace.rebase(qs, ms, definitions);
            quads.extend(qs.drain(..qs.len().min(4096 - quads.len())));
            meshes.extend_from_slice(&ms[..ms.len().min(4096 - meshes.len())]);
        });
        (quads, meshes)
    }
    pub(crate) fn summon_matches(&self, cue: usize, target_list_index: Option<usize>, summon: Option<usize>) -> bool {
        summon.is_none() || self.cues[cue].active_summon(target_list_index.map_or(0, |i| i + 1), self.time) == summon
    }

    pub(crate) fn visit_dissolves(&self, mut f: impl FnMut(usize, &icexiv_avfx::sim::VfxDissolveInstance)) {
        for live in &self.live {
            let cue = &self.cues[live.cue];
            if !self.disabled_occurrences.contains(&cue.event) {
                for packet in live.playback.observed_dissolve_instances() { f(live.cue, packet); }
            }
        }
    }

    pub(crate) fn visit_auras(&self, mut f: impl FnMut(usize, crate::assets::VfxModelSkinInstance)) {
        for live in &self.live {
            let cue = &self.cues[live.cue];
            if cue.aura_particles.is_empty() || self.disabled_occurrences.contains(&cue.event) { continue; }
            for mut instance in live.playback.observed_model_skin_instances() {
                for i in 0..4 {
                    instance.aura_color_begin[i] *= cue.document_color[i];
                    instance.aura_color_end[i] *= cue.document_color[i];
                }
                f(live.cue, instance);
            }
        }
    }

    pub(crate) fn visit_packets(
        &self,
        mut f: impl FnMut(
            [f32; 3],
            f32,
            usize,
            usize,
            &mut Vec<VfxQuad>,
            &mut Vec<VfxMeshInstance>,
            &crate::render::ParticleMaterials,
            Option<[f32; 3]>,
            [f32; 4],
        ),
    ) {
        let (mut qs, mut ms) = (vec![], vec![]);
        for l in &self.live {
            let c = &self.cues[l.cue];
            if self.disabled_occurrences.contains(&c.event) {
                continue;
            }
            let a = &self.assets[c.asset];
            l.playback.sample(&mut qs, &mut ms);
            ms.retain(|mesh| {
                let count = a.file.models.len();
                mesh.model_index < count && mesh.morph.is_none_or(|target| target.model_index < count)
            });
            let tex = |i: i32| {
                if i < 0 {
                    i
                } else if (i as usize) < a.file.texture_paths.len() {
                    a.texture_base + i
                } else {
                    i32::MAX
                }
            };
            for q in &mut qs {
                q.texture_indexes = q.texture_indexes.map(tex);
                q.texture_palette_index = tex(q.texture_palette_index);
                q.texture_distortion_index = tex(q.texture_distortion_index);
            }
            for m in &mut ms {
                m.model_index += a.model_base;
                if let Some(target) = &mut m.morph {
                    target.model_index += a.model_base;
                }
                m.texture_indexes = m.texture_indexes.map(tex);
                m.texture_distortion_index = tex(m.texture_distortion_index);
                m.texture_normal_index = tex(m.texture_normal_index);
                m.texture_palette_index = tex(m.texture_palette_index);
                m.reflection_texture_index = tex(m.reflection_texture_index);
            }
            f(
                c.document.position,
                a.file.global.soft_key_offset,
                l.cue,
                a.file.particles.len(),
                &mut qs,
                &mut ms,
                &a.materials,
                self.view.map(|view| view.camera.position),
                c.document_color,
            );
        }
    }
}
