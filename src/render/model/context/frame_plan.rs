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
        plan.schedule_vfx_passes(draws, water, inputs);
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
    /// Schedule VFX passes while tracking `depth_dirty`:
    /// - `Decal` items always get their own pass because they sample `SceneDepth` directly.
    /// - Non-decal `Regular` and `Soft` items share one `Vfx` render pass in strict global
    ///   `draw_order` until a `depth_write = true` item dirties `SceneDepth` before a later
    ///   `Soft` item (which forces a fresh `SoftDepth` snapshot and a new `Vfx` pass).
    /// - When a non-decal run contains a `Soft` item before any `depth_write = true` item
    ///   and `depth_dirty` is true, `SoftDepth` is hoisted once before the merged pass.
    fn schedule_vfx_passes(
        &mut self,
        draws: &[(usize, VfxDrawItem)],
        water: bool,
        inputs: impl Fn(&(usize, VfxDrawItem)) -> SceneInputs,
    ) {
        use Phase as P;
        use Resource::*;
        let mut depth_dirty = true;
        let mut cursor = 0;
        while cursor < draws.len() {
            if draws[cursor].1.segment() == VfxDrawSegment::Decal {
                let seg_start = cursor;
                while cursor < draws.len() && draws[cursor].1.segment() == VfxDrawSegment::Decal {
                    cursor += 1;
                }
                let segment = &draws[seg_start..cursor];
                let mut reads = Resources::default();
                reads.push(SceneDepth);
                if segment.iter().any(|d| inputs(d).current) {
                    reads.push(Snapshot);
                }
                if segment.iter().any(|d| inputs(d).previous) {
                    reads.push(HistoryColor);
                }
                if water {
                    reads.push(WaterDepth);
                }
                let node = self.add(P::Vfx(VfxDrawSegment::Decal), &[], &[SceneColor]);
                node.reads = reads;
                node.range = seg_start..cursor;
                continue;
            }

            let pass_start = cursor;
            let mut needs_soft_before_write = false;
            {
                let mut probe = pass_start;
                while probe < draws.len() && draws[probe].1.segment() != VfxDrawSegment::Decal {
                    let item = draws[probe].1;
                    if item.segment() == VfxDrawSegment::Soft {
                        needs_soft_before_write = true;
                        break;
                    }
                    if item.writes_depth() {
                        break;
                    }
                    probe += 1;
                }
            }
            if needs_soft_before_write && depth_dirty {
                self.add(P::SoftDepth, &[SceneDepth], &[SoftDepth]).range =
                    pass_start..pass_start + 1;
                depth_dirty = false;
            }

            let mut pass_has_soft = false;
            let mut pass_writes_depth = false;
            while cursor < draws.len() && draws[cursor].1.segment() != VfxDrawSegment::Decal {
                let item = draws[cursor].1;
                let is_soft = item.segment() == VfxDrawSegment::Soft;
                if is_soft && depth_dirty {
                    break;
                }
                pass_has_soft |= is_soft;
                if item.writes_depth() {
                    depth_dirty = true;
                    pass_writes_depth = true;
                }
                cursor += 1;
            }

            let segment = &draws[pass_start..cursor];
            let mut reads = Resources::default();
            reads.push(SceneDepth);
            if segment.iter().any(|d| inputs(d).current) {
                reads.push(Snapshot);
            }
            if segment.iter().any(|d| inputs(d).previous) {
                reads.push(HistoryColor);
            }
            if pass_has_soft {
                reads.push(SoftDepth);
            }
            let kind = if pass_has_soft {
                VfxDrawSegment::Soft
            } else {
                VfxDrawSegment::Regular
            };
            let node = self.add(P::Vfx(kind), &[], &[SceneColor]);
            node.reads = reads;
            if pass_writes_depth {
                node.writes.push(SceneDepth);
            }
            node.range = pass_start..cursor;
        }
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

    fn test_quad(soft_particle: bool, depth_write: bool) -> (usize, VfxDrawItem) {
        (
            0,
            VfxDrawItem::Quad(VfxDrawRange {
                draw_layer: 0,
                priority: 1,
                draw_order: None,
                last_draw_order: None,
                blend_mode: VfxBlendMode::Add,
                depth_mode: usize::from(depth_write),
                cull_mode: 0,
                double_group: None,
                line_list: false,
                soft_particle,
                screen_copy: false,
                vertex_count: 6,
                group: 0,
                start: 0,
                count: 1,
            }),
        )
    }

    fn test_decal() -> (usize, VfxDrawItem) {
        (
            0,
            VfxDrawItem::Decal(
                VfxDecalDrawRange {
                    draw_layer: 0,
                    priority: 1,
                    draw_order: None,
                    last_draw_order: None,
                    blend_mode: VfxBlendMode::Blend,
                    depth_type: 0,
                    ring: false,
                    screen_copy: false,
                    group: 0,
                    start: 0,
                    count: 1,
                },
                DecalReceiver::Scene,
            ),
        )
    }

    fn scheduled_vfx(draws: &[(usize, VfxDrawItem)]) -> (FramePlan, Vec<(Phase, Range<usize>)>) {
        let mut plan = FramePlan::default();
        plan.add(Phase::Opaque, &[], &[Resource::SceneColor, Resource::SceneDepth]);
        plan.schedule_vfx_passes(draws, false, |_| SceneInputs::default());
        plan.finish(ModelRenderOptions::default(), false, false);
        let vfx_nodes = plan
            .nodes
            .iter()
            .filter(|n| matches!(n.phase, Phase::SoftDepth | Phase::Vfx(_)))
            .map(|n| (n.phase, n.range.clone()))
            .collect();
        (plan, vfx_nodes)
    }

    #[test]
    fn merges_interleaved_non_depth_writing_regular_and_soft_vfx_into_one_pass() {
        // Mirrors #33254 (fun_b0_m1026): Regular -> Soft -> Regular -> Soft, all depth_write=false.
        let draws = [
            test_quad(false, false),
            test_quad(true, false),
            test_quad(false, false),
            test_quad(true, false),
            test_quad(true, false),
        ];
        let (plan, nodes) = scheduled_vfx(&draws);
        assert_eq!(
            nodes,
            vec![
                (Phase::SoftDepth, 0..1),
                (Phase::Vfx(VfxDrawSegment::Soft), 0..5),
            ]
        );
        // SoftDepth target and pass are always 1x single-sample even under 4x MSAA.
        let ledger = plan.ledger(
            ModelRenderOptions {
                msaa_samples: 4,
                ..Default::default()
            },
            [816, 760],
            wgpu::TextureFormat::Rgba8UnormSrgb,
            false,
        );
        let soft_target = ledger
            .targets
            .iter()
            .find(|t| t.name == "soft depth")
            .expect("soft depth target present");
        assert_eq!(soft_target.samples, 1);
        let soft_pass = ledger
            .passes
            .iter()
            .find(|p| p.phase == "SoftDepth")
            .expect("SoftDepth pass present");
        assert_eq!(soft_pass.samples, 1);
    }

    #[test]
    fn regular_only_vfx_skips_soft_depth() {
        let draws = [test_quad(false, false), test_quad(false, true)];
        let (_, nodes) = scheduled_vfx(&draws);
        assert_eq!(nodes, vec![(Phase::Vfx(VfxDrawSegment::Regular), 0..2)]);
    }

    #[test]
    fn depth_write_before_soft_splits_and_refreshes_soft_depth() {
        // Case 1: Regular(depth_write=true) -> Soft(depth_write=false)
        let draws_a = [test_quad(false, true), test_quad(true, false)];
        assert_eq!(
            scheduled_vfx(&draws_a).1,
            vec![
                (Phase::Vfx(VfxDrawSegment::Regular), 0..1),
                (Phase::SoftDepth, 1..2),
                (Phase::Vfx(VfxDrawSegment::Soft), 1..2),
            ]
        );

        // Case 2: Soft(dw=false) -> Regular(dw=true) -> Soft(dw=false)
        let draws_b = [
            test_quad(true, false),
            test_quad(false, true),
            test_quad(true, false),
        ];
        assert_eq!(
            scheduled_vfx(&draws_b).1,
            vec![
                (Phase::SoftDepth, 0..1),
                (Phase::Vfx(VfxDrawSegment::Soft), 0..2),
                (Phase::SoftDepth, 2..3),
                (Phase::Vfx(VfxDrawSegment::Soft), 2..3),
            ]
        );

        // Case 3: Soft(dw=true) -> Soft(dw=false)
        let draws_c = [test_quad(true, true), test_quad(true, false)];
        assert_eq!(
            scheduled_vfx(&draws_c).1,
            vec![
                (Phase::SoftDepth, 0..1),
                (Phase::Vfx(VfxDrawSegment::Soft), 0..1),
                (Phase::SoftDepth, 1..2),
                (Phase::Vfx(VfxDrawSegment::Soft), 1..2),
            ]
        );
    }

    #[test]
    fn decal_between_soft_segments_does_not_dirty_depth() {
        let draws = [test_quad(true, false), test_decal(), test_quad(true, false)];
        assert_eq!(
            scheduled_vfx(&draws).1,
            vec![
                (Phase::SoftDepth, 0..1),
                (Phase::Vfx(VfxDrawSegment::Soft), 0..1),
                (Phase::Vfx(VfxDrawSegment::Decal), 1..2),
                (Phase::Vfx(VfxDrawSegment::Soft), 2..3),
            ]
        );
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
