use super::*;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Resource {
    Shadow,
    Motion,
    AmbientOcclusion,
    PointShadow,
    WaterDepth,
    DecalSeed,
    Mirror,
    SceneColor,
    SceneDepth,
    ScatterMrt,
    FurSnapshot,
    Snapshot,
    SoftDepth,
    Refraction,
    Accumulation,
    HistoryColor,
    TemporalHistory,
    Mask,
    PostPingPong,
    StarAccumulation,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    PointShadow,
    Shadow,
    Motion,
    AmbientOcclusion,
    DecalSeed,
    WaterDepth,
    Mirror,
    Opaque,
    ScatterMrt,
    FurSnapshot,
    FurDirectional,
    FurFinish,
    Diffusion,
    Fog,
    FogBlend,
    Refraction,
    DitherDepth,
    Transparent,
    Accumulate,
    Composite,
    Additive,
    Snapshot,
    SoftDepth,
    Vfx(VfxDrawSegment),
    Mask,
    HistoryCopy,
    Effects,
    Lens,
    Bloom,
    StarBlur,
    Grade,
    Compose,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::PointShadow => "PointShadow",
            Self::Shadow => "Shadow",
            Self::Motion => "Motion",
            Self::AmbientOcclusion => "AmbientOcclusion",
            Self::DecalSeed => "DecalSeed",
            Self::WaterDepth => "WaterDepth",
            Self::Mirror => "Mirror",
            Self::Opaque => "Opaque",
            Self::ScatterMrt => "ScatterMrt",
            Self::FurSnapshot => "FurSnapshot",
            Self::FurDirectional => "FurDirectional",
            Self::FurFinish => "FurFinish",
            Self::Diffusion => "Diffusion",
            Self::Fog => "Fog",
            Self::FogBlend => "FogBlend",
            Self::Refraction => "Refraction",
            Self::DitherDepth => "DitherDepth",
            Self::Transparent => "Transparent",
            Self::Accumulate => "Accumulate",
            Self::Composite => "Composite",
            Self::Additive => "Additive",
            Self::Snapshot => "Snapshot",
            Self::SoftDepth => "SoftDepth",
            Self::Vfx(_) => "Vfx",
            Self::Mask => "Mask",
            Self::HistoryCopy => "HistoryCopy",
            Self::Effects => "Effects",
            Self::Lens => "Lens",
            Self::Bloom => "Bloom",
            Self::StarBlur => "StarBlur",
            Self::Grade => "Grade",
            Self::Compose => "Compose",
        }
    }
}
#[derive(Default, Debug, Clone, Copy)]
struct Resources(u32);
impl Resources {
    fn push(&mut self, r: Resource) {
        self.0 |= 1 << (r as u32);
    }
    fn contains(self, r: Resource) -> bool {
        self.0 & (1 << (r as u32)) != 0
    }
}
impl From<&[Resource]> for Resources {
    fn from(items: &[Resource]) -> Self {
        let mut set = Self::default();
        for &r in items {
            set.push(r);
        }
        set
    }
}

#[derive(Clone, Copy)]
pub(super) struct Features {
    pub point_layers: u32,
    pub material: bool,
    pub water: bool,
    pub mirror_layers: u32,
    pub diffuse: bool,
    pub fur: bool,
    pub fog: bool,
    pub refract: bool,
    pub mask: Option<SceneInputs>,
    pub effects: bool,
    pub grade: bool,
    pub material_history: bool,
    pub additive: bool,
    pub dither: bool,
}

#[derive(Debug)]
pub(super) struct Node {
    pub phase: Phase,
    pub range: Range<usize>,
    reads: Resources,
    writes: Resources,
    pub resolve: bool,
}

#[derive(Default, Debug)]
pub(super) struct FramePlan {
    pub nodes: Vec<Node>,
    pub point_layers: u32,
    pub mirror_layers: u32,
}

impl FramePlan {
    pub fn add(&mut self, phase: Phase, reads: &[Resource], writes: &[Resource]) -> &mut Node {
        self.nodes.push(Node {
            phase,
            reads: reads.into(),
            writes: writes.into(),
            range: 0..0,
            resolve: false,
        });
        self.nodes.last_mut().unwrap()
    }
    pub fn active(&self, phase: Phase) -> bool {
        self.nodes.iter().any(|n| n.phase == phase)
    }
    fn reads(&self, r: Resource) -> bool {
        self.nodes.iter().any(|n| n.reads.contains(r))
    }
    // A snapshot closes a color version. Only its last attachment writer
    // resolves it. Later writes still load the multisampled attachment.
    fn resolve_versions(&mut self) {
        use Resource::*;
        let mut needed = true;
        for n in self.nodes.iter_mut().rev() {
            if n.writes.contains(SceneColor) {
                n.resolve = needed;
                needed = false;
            }
            if n.reads.contains(SceneColor) {
                needed = true;
            }
        }
    }
    pub fn build(
        options: ModelRenderOptions,
        features: Features,
        transparent: &[SceneTransparentDraw],
        weighted: impl Fn(&SceneTransparentDraw) -> bool,
        draws: &[(usize, VfxDrawItem)],
        batches: &[&VfxParticles],
    ) -> Self {
        let Features {
            point_layers,
            material,
            water,
            mirror_layers,
            diffuse,
            fur,
            fog,
            refract,
            mask,
            effects,
            grade,
            material_history,
            additive,
            dither,
        } = features;
        let mirror = mirror_layers > 0;
        use Phase as P;
        use Resource::*;
        let mut plan = Self {
            point_layers,
            mirror_layers: if refract { mirror_layers } else { 0 },
            ..Default::default()
        };
        let mut inputs = Vec::new();
        for (enabled, phase, output) in [
            (point_layers > 0, P::PointShadow, PointShadow),
            (options.needs_motion(), P::Motion, Motion),
            (options.shadows_enabled, P::Shadow, Shadow),
            (
                options.ao_mode != AoMode::Off,
                P::AmbientOcclusion,
                AmbientOcclusion,
            ),
            (material, P::DecalSeed, DecalSeed),
            (water, P::WaterDepth, WaterDepth),
            (mirror, P::Mirror, Mirror),
        ] {
            if enabled {
                let deps: &[Resource] = if phase == P::AmbientOcclusion && options.temporal_ao() {
                    &[Motion]
                } else {
                    &[]
                };
                plan.add(phase, deps, &[output]);
                if !matches!(output, WaterDepth | Mirror | Motion) {
                    inputs.push(output);
                }
            }
        }
        plan.add(P::Opaque, &inputs, &[SceneColor, SceneDepth]);
        if diffuse || fur {
            plan.add(
                P::ScatterMrt,
                &inputs,
                &[ScatterMrt, SceneColor, SceneDepth],
            );
        }
        if fur {
            plan.add(P::FurSnapshot, &[SceneColor], &[FurSnapshot]);
            plan.add(P::FurDirectional, &[FurSnapshot, ScatterMrt], &[SceneColor]);
            if options.fur_blur == FurBlurMode::TwoPass {
                plan.add(P::FurSnapshot, &[SceneColor], &[FurSnapshot]);
                plan.add(P::FurFinish, &[FurSnapshot, ScatterMrt], &[SceneColor]);
            }
        }
        if diffuse {
            plan.add(P::Diffusion, &[ScatterMrt], &[SceneColor]);
        }
        if (diffuse || fur) && dither && !refract {
            plan.add(P::DitherDepth, &[SceneDepth], &[SceneDepth]);
        }
        if fog {
            plan.add(P::Fog, &[SceneDepth], &[SceneColor]);
            plan.add(P::FogBlend, &[SceneDepth], &[SceneColor, SceneDepth]);
        }
        if refract {
            plan.add(P::Refraction, &[SceneColor, SceneDepth], &[Refraction]);
            if dither {
                plan.add(P::DitherDepth, &[SceneDepth], &[SceneDepth]);
            }
            inputs.push(Refraction);
            if mirror {
                inputs.push(Mirror);
            }
        }
        inputs.push(SceneDepth);
        let mut start = 0;
        for run in transparent.chunk_by(|a, b| weighted(a) == weighted(b)) {
            let end = start + run.len();
            if weighted(&run[0]) {
                plan.add(P::Accumulate, &inputs, &[Accumulation]).range = start..end;
                plan.add(P::Composite, &[Accumulation], &[SceneColor]);
            } else {
                plan.add(P::Transparent, &inputs, &[SceneColor, SceneDepth])
                    .range = start..end;
            }
            start = end;
        }
        if additive {
            plan.add(P::Additive, &[SceneDepth], &[SceneColor]);
        }
        let inputs = |(i, item): &(usize, VfxDrawItem)| batches[*i].scene_inputs[item.group()];
        if draws.iter().any(|d| inputs(d).current) || mask.is_some_and(|m| m.current) {
            plan.add(P::Snapshot, &[SceneColor], &[Snapshot]);
        }
        start = 0;
        for segment in draws.chunk_by(|a, b| a.1.segment() == b.1.segment()) {
            let kind = segment[0].1.segment();
            let mut reads = Resources::default();
            reads.push(SceneDepth);
            if segment.iter().any(|d| inputs(d).current) {
                reads.push(Snapshot);
            }
            if segment.iter().any(|d| inputs(d).previous) {
                reads.push(HistoryColor);
            }
            if kind == VfxDrawSegment::Soft {
                plan.add(P::SoftDepth, &[SceneDepth], &[SoftDepth]).range = start..start + 1;
                reads.push(SoftDepth);
            }
            if kind == VfxDrawSegment::Decal && water {
                reads.push(WaterDepth);
            }
            let node = plan.add(P::Vfx(kind), &[], &[SceneColor]);
            node.reads = reads;
            if kind != VfxDrawSegment::Decal {
                node.writes.push(SceneDepth);
            }
            node.range = start..start + segment.len();
            start += segment.len();
        }
        if let Some(m) = mask {
            let n = plan.add(P::Mask, &[], &[Mask]);
            if m.current {
                n.reads.push(Snapshot);
            }
            if m.previous {
                n.reads.push(HistoryColor);
            }
        }
        if material_history && material {
            plan.nodes
                .iter_mut()
                .find(|n| n.phase == P::DecalSeed)
                .unwrap()
                .reads
                .push(HistoryColor);
        }
        plan.finish(options, effects, grade);
        plan
    }
    fn finish(&mut self, options: ModelRenderOptions, effects: bool, grade: bool) {
        use Phase as P;
        use Resource::*;
        if self.reads(HistoryColor) {
            self.add(P::HistoryCopy, &[SceneColor], &[HistoryColor]);
        }
        if effects {
            self.add(P::Effects, &[SceneColor], &[PostPingPong]);
        }
        if options.taa_enabled || options.depth_of_field.is_some() {
            let lens = self.add(P::Lens, &[SceneDepth, SceneColor], &[PostPingPong]);
            if options.taa_enabled {
                lens.reads.push(TemporalHistory);
                if !options.taa_camera_only {
                    lens.reads.push(Motion);
                }
                lens.writes.push(TemporalHistory);
            }
        }
        let bloom = options.bloom_strength() > 0.;
        if bloom {
            self.add(P::Bloom, &[SceneColor], &[PostPingPong]);
        }
        if options.chromatic_stars() {
            self.add(P::StarBlur, &[PostPingPong], &[StarAccumulation]);
        }
        self.add(
            if grade { P::Grade } else { P::Compose },
            if options.chromatic_stars() {
                &[SceneColor, PostPingPong, StarAccumulation]
            } else if bloom {
                &[SceneColor, PostPingPong]
            } else {
                &[SceneColor]
            },
            &[Output],
        );
        self.resolve_versions();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn last_writer_resolves_each_sampled_version() {
        let mut plan = FramePlan::default();
        for phase in [
            Phase::Opaque,
            Phase::Transparent,
            Phase::Snapshot,
            Phase::Vfx(VfxDrawSegment::Soft),
        ] {
            if phase == Phase::Snapshot {
                plan.add(phase, &[Resource::SceneColor], &[Resource::Snapshot]);
            } else {
                plan.add(phase, &[], &[Resource::SceneColor]);
            }
        }
        plan.finish(Default::default(), false, false);
        assert_eq!(
            plan.nodes
                .iter()
                .filter(|n| n.resolve)
                .map(|n| n.phase)
                .collect::<Vec<_>>(),
            [Phase::Transparent, Phase::Vfx(VfxDrawSegment::Soft)]
        );
    }
    #[test]
    fn star_ledger_1080p() {
        let bill = |tier, bloom, mode, rounds| {
            let o = ModelRenderOptions {
                quality_tier: tier,
                bloom,
                star_blur: mode,
                star_blur_rounds: rounds,
                ..Default::default()
            };
            let mut plan = FramePlan::default();
            plan.finish(o, false, false);
            let ledger = plan.ledger(o, [1920, 1080], wgpu::TextureFormat::Rgba8Unorm, false);
            let targets: Vec<_> = ledger
                .targets
                .iter()
                .filter(|t| t.name.starts_with("star "))
                .collect();
            assert!(
                targets
                    .iter()
                    .all(|t| t.bytes == 259_200 && t.size == [240, 135])
            );
            let bytes = targets.iter().map(|t| t.bytes).sum::<u64>();
            let passes = ledger
                .passes
                .iter()
                .filter(|p| p.phase == "StarBlur")
                .count();
            eprintln!("LEDGER {tier:?} {bloom} {mode:?} {rounds} {bytes} {passes}");
            (bytes, passes, ledger.peak_bytes)
        };
        use QualityTier::*;
        use StarBlurMode::*;
        let off = bill(High, true, Off, 3);
        assert_eq!((off.0, off.1), (0, 0));
        for tier in [High, Medium] {
            for rounds in [2, 3] {
                let (bytes, passes, total) = bill(tier, true, Chromatic, rounds);
                assert_eq!(bytes, 777_600);
                assert_eq!(passes, 1 + 4 * rounds as usize);
                assert_eq!(total - off.2, bytes);
            }
        }
        assert_eq!(bill(High, false, Chromatic, 3).0, 0);
        assert_eq!(bill(Low, true, Chromatic, 3).0, 0);
        assert_eq!(bill(High, true, StarBlurMode::Auto, 3).0, 0);
    }

    #[test]
    fn only_previous_scene_consumers_schedule_history_copy() {
        for history in [false, true] {
            let mut plan = FramePlan::default();
            if history {
                plan.add(Phase::Mask, &[Resource::HistoryColor], &[Resource::Mask]);
            }
            plan.finish(
                ModelRenderOptions {
                    taa_enabled: true,
                    ..Default::default()
                },
                false,
                false,
            );
            assert_eq!(plan.active(Phase::HistoryCopy), history);
            assert!(plan.reads(Resource::TemporalHistory));
        }
    }
}

/// Solve before allocating any viewport-dependent attachments. Never promote
/// an explicit preset or exceed the host cap, even for a mandatory-only frame.
pub(super) fn solve<T>(
    caps: &DeviceCapabilities,
    mut o: ModelRenderOptions,
    mut evaluate: impl FnMut(ModelRenderOptions) -> (T, FrameResourceLedger),
) -> Result<(ModelRenderOptions, T, FrameResourceLedger), crate::render::RenderError> {
    use QualityTier::*;
    if o.quality_tier == Auto {
        o.quality_tier = if caps.software_fallback { Low } else { High };
    }
    o.msaa_samples = o.msaa_samples();
    if !caps.sample_counts.contains(&o.msaa_samples) {
        o.msaa_samples = 1;
    }
    loop {
        if o.quality_tier == Low {
            o.skin_screen_diffusion = false;
            o.material_diffusion = false;
            o.fur_blur = FurBlurMode::Off;
            o.bloom = false;
            o.ao_mode = AoMode::Off;
            o.ao_temporal = false;
            o.taa_enabled = false;
            o.shadows_enabled = false;
            o.water_planar_reflections = false;
            o.weighted_oit = false;
            o.depth_of_field = None;
        }
        let (plan, ledger) = evaluate(o);
        let required = ledger
            .passes
            .iter()
            .map(|p| p.color_bytes_per_sample)
            .max()
            .unwrap_or(0);
        if ledger.peak_bytes <= o.offscreen_budget_bytes && required <= caps.color_bytes_per_sample
        {
            return Ok((o, plan, ledger));
        }
        if o.msaa_samples > 1 {
            o.msaa_samples = 1;
        } else if o.quality_tier == High {
            o.quality_tier = Medium;
        } else if o.quality_tier == Medium {
            o.quality_tier = Low;
        } else {
            return Err(crate::render::RenderError::FrameBudget {
                bytes: ledger.peak_bytes,
                limit: o.offscreen_budget_bytes,
                color: required,
                color_limit: caps.color_bytes_per_sample,
            });
        }
    }
}
