//! Logical offscreen storage. Targets are allocated before encoding and cached
//! through submission, so even attachments used in disjoint phases co-reside.
//! Excludes the caller's output, material assets, buffers and driver padding.
use super::*;
use wgpu::TextureFormat as F;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCapabilities {
    pub sampled_textures: u32,
    pub samplers: u32,
    pub storage_buffers: u32,
    pub storage_textures: u32,
    pub color_bytes_per_sample: u32,
    pub sample_counts: Vec<u32>,
    pub compute: bool,
}

impl DeviceCapabilities {
    pub(super) fn new(l: wgpu::Limits, features: wgpu::Features) -> Self {
        // Device guarantees for the renderer's supported attachment set.
        // No inference about physical VRAM or adapter-only extensions.
        let sample_counts = [1, 4]
            .into_iter()
            .filter(|&n| {
                [POST_FORMAT, F::Depth24Plus, F::R8Unorm].iter().all(|f| {
                    f.guaranteed_format_features(features)
                        .flags
                        .sample_count_supported(n)
                })
            })
            .collect();
        Self {
            sampled_textures: l.max_sampled_textures_per_shader_stage,
            samplers: l.max_samplers_per_shader_stage,
            storage_buffers: l.max_storage_buffers_per_shader_stage,
            storage_textures: l.max_storage_textures_per_shader_stage,
            color_bytes_per_sample: l.max_color_attachment_bytes_per_sample,
            sample_counts,
            compute: [
                l.max_compute_workgroup_storage_size,
                l.max_compute_invocations_per_workgroup,
                l.max_compute_workgroup_size_x,
                l.max_compute_workgroup_size_y,
                l.max_compute_workgroup_size_z,
                l.max_compute_workgroups_per_dimension,
            ]
            .into_iter()
            .all(|v| v > 0),
        }
    }
}

#[derive(Debug)]
pub struct FramePass {
    pub phase: &'static str,
    pub layout: &'static str,
    pub color_formats: Vec<F>,
    pub samples: u32,
    pub size: [u32; 2],
    pub color_bytes_per_sample: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FrameTargetCost {
    pub name: &'static str,
    pub format: F,
    pub size: [u32; 2],
    pub samples: u32,
    pub layers: u32,
    pub bytes: u64,
    /// Inclusive residency in the pass list, including idle time between uses.
    pub first_pass: usize,
    pub last_pass: usize,
}

#[derive(Default, Debug)]
pub struct FrameResourceLedger {
    pub passes: Vec<FramePass>,
    pub targets: Vec<FrameTargetCost>,
    pub peak_bytes: u64,
    pub effective_samples: u32,
    pub tier: QualityTier,
    pub ao_size: Option<[u32; 2]>,
}

impl FrameResourceLedger {
    pub fn peak_mib(&self) -> f64 {
        self.peak_bytes as f64 / 1048576.
    }

    fn pass(
        &mut self,
        phase: Phase,
        layout: &'static str,
        size: [u32; 2],
        samples: u32,
        formats: &[F],
    ) {
        let color_bytes_per_sample = formats
            .iter()
            .map(|f| f.target_pixel_byte_cost().unwrap())
            .sum();
        assert!(
            color_bytes_per_sample <= 32,
            "{layout} exceeds 32 bytes/sample"
        );
        self.passes.push(FramePass {
            phase: phase.label(),
            layout,
            size,
            samples,
            color_formats: formats.to_vec(),
            color_bytes_per_sample,
        });
    }
    fn target(&mut self, name: &'static str, format: F, size: [u32; 2], samples: u32, layers: u32) {
        let cost = match format {
            F::Depth24Plus => 4,
            _ => format.block_copy_size(None).unwrap(),
        };
        let bytes = [size[0], size[1], samples, layers, cost]
            .into_iter()
            .map(u64::from)
            .fold(1, u64::saturating_mul);
        self.targets.push(FrameTargetCost {
            name,
            format,
            size,
            samples,
            layers,
            bytes,
            first_pass: 0,
            last_pass: self.passes.len() - 1,
        });
        self.peak_bytes = self.peak_bytes.saturating_add(bytes);
    }
    fn target_with_bytes(
        &mut self,
        name: &'static str,
        format: F,
        size: [u32; 2],
        samples: u32,
        layers: u32,
        bytes: u64,
    ) {
        self.targets.push(FrameTargetCost {
            name,
            format,
            size,
            samples,
            layers,
            bytes,
            first_pass: 0,
            last_pass: self.passes.len() - 1,
        });
        self.peak_bytes = self.peak_bytes.saturating_add(bytes);
    }
    fn hdr(&mut self, name: &'static str, size: [u32; 2], samples: u32) {
        self.target(name, POST_FORMAT, size, samples, 1);
        if samples > 1 {
            self.target(name, POST_FORMAT, size, 1, 1);
        }
    }
}

impl FramePlan {
    pub(super) fn ledger(
        &self,
        o: ModelRenderOptions,
        size: [u32; 2],
        output: F,
        parallel: bool,
    ) -> FrameResourceLedger {
        use Phase::*;
        let n = o.msaa_samples;
        let ao_size = visibility::ao_size(size, o);
        let half = size.map(|s| (s / 2).max(1));
        let mut l = FrameResourceLedger {
            effective_samples: n,
            tier: o.quality_tier,
            ao_size,
            ..Default::default()
        };
        let hdr = POST_FORMAT;
        let depth = F::Depth24Plus;
        let shadow = [visibility::cascade_size(o).side; 2];
        let point = [point_shadow::WIDTH; 2];
        for node in &self.nodes {
            let p = node.phase;
            match p {
                PointShadow => l.pass(p, "point depth", point, 1, &[]),
                Shadow => l.pass(p, "cascade depth", shadow, 1, &[]),
                Motion => l.pass(
                    p,
                    "velocity and expected prior Z",
                    size,
                    1,
                    &[F::Rg16Float, F::R16Float],
                ),
                AmbientOcclusion => {
                    let ao = ao_size.unwrap();
                    l.pass(p, "AO depth", ao, 1, &[]);
                    if o.ao_mode == AoMode::Gtao {
                        l.pass(p, "AO depth pyramid", ao, 1, &[F::R16Float]);
                    }
                    l.pass(p, "AO raw", ao, 1, &[visibility::raw_format(o.ao_mode)]);
                    l.pass(p, "AO bilateral", ao, 1, &[F::Rg16Float]);
                    if o.temporal_ao() {
                        l.pass(p, "AO temporal", ao, 1, &[F::Rg16Float]);
                    }
                }
                DecalSeed => {
                    l.pass(p, "decal seed", size, n, &[hdr]);
                    l.pass(p, "decal projection", size, n, &[hdr; 2]);
                    // Each MSAA sample resolves to a distinct single-sample array layer.
                    l.pass(p, "decal layers", size, 1, &[hdr; 4][..n as usize]);
                }
                SoftDepth | WaterDepth => l.pass(p, "depth", size, n, &[]),
                Mirror => l.pass(p, "reflection", size, 1, &[hdr]),
                ScatterMrt => l.pass(p, "scene + glare + light + guide", size, n, &[hdr; 4]),
                FurSnapshot => l.pass(p, "copy HDR scene", size, 1, &[]),
                FurDirectional | FurFinish => l.pass(p, "fur", size, n, &[hdr]),
                Diffusion => {
                    l.pass(p, "horizontal", size, 1, &[hdr]);
                    l.pass(p, "irradiance correction", size, n, &[hdr]);
                }
                Refraction => l.pass(p, "packed depth", size, 1, &[F::Rg32Uint]),
                Accumulate => l.pass(p, "OIT", size, n, &[hdr, F::R8Unorm, hdr]),
                Mask => l.pass(p, "parallel mask", half, 1, &[hdr]),
                Vfx(_) => l.pass(p, "scene", size, n, &[hdr]),
                HistoryCopy | Snapshot => l.pass(p, "copy", size, 1, &[]),
                StarBlur => {
                    let reduced = star::size(size);
                    l.pass(p, "star source in ping", reduced, 1, &[hdr]);
                    for _ in 0..4 {
                        for _ in 1..o.star_blur_rounds {
                            l.pass(p, "star filter", reduced, 1, &[hdr]);
                        }
                        l.pass(p, "star accumulate", reduced, 1, &[hdr]);
                    }
                }
                Effects | Bloom | Lens => l.pass(p, "post", size, 1, &[hdr]),
                Grade | Compose => l.pass(p, "output", size, 1, &[output]),
                Opaque | DitherDepth | Fog | FogBlend | Transparent | Additive | Composite => {
                    l.pass(p, "scene + glare", size, n, &[hdr; 2])
                }
            }
        }
        l.hdr("scene", size, n);
        l.hdr("glare", size, n);
        l.target("depth", depth, size, n, 1);
        if self.active(ScatterMrt) {
            l.hdr("scatter light and depth", size, n);
            l.hdr("scatter guide", size, n);
        }
        if self.active(FurSnapshot) {
            l.target("fur scene snapshot", hdr, size, 1, 1);
        }
        if self.active(Diffusion) {
            l.target("horizontal diffusion", hdr, size, 1, 1);
        }
        if self.active(Shadow) {
            l.target(
                "cascades",
                F::Depth32Float,
                shadow,
                1,
                visibility::cascade_size(o).layers,
            );
        }
        if self.active(PointShadow) {
            l.target(
                "point shadows",
                F::Depth32Float,
                point,
                1,
                self.point_layers,
            );
        }
        if o.needs_motion() {
            l.target("velocity", F::Rg16Float, size, 1, 1);
            l.target("motion depth", F::Depth32Float, size, 1, 1);
            l.target("expected previous Z", F::R16Float, size, 1, 1);
            if o.taa_enabled && !o.taa_camera_only {
                l.target("previous motion depth", F::Depth32Float, size, 1, 1);
            }
        }
        if let Some(ao) = ao_size {
            if o.temporal_ao() {
                l.target("AO history", F::Rg16Float, ao, 1, 1);
            }
            l.target("AO depth", F::Depth32Float, ao, 1, 1);
            if o.ao_mode == AoMode::Gtao {
                l.target_with_bytes(
                    "AO depth pyramid",
                    F::R16Float,
                    ao,
                    1,
                    visibility::depth_pyramid_levels(ao),
                    visibility::depth_pyramid_bytes(ao),
                );
            }
            l.target("AO raw", visibility::raw_format(o.ao_mode), ao, 1, 1);
            l.target("AO bilateral", F::Rg16Float, ao, 1, 1);
        }
        if self.active(DecalSeed) {
            l.target("decal parameters", hdr, size, n, 1);
            l.target("decal albedo", hdr, size, n, 1);
            l.target("decal depth", depth, size, n, 1);
            l.target("decal sample layers", hdr, size, 1, n);
        }
        if self.active(WaterDepth) {
            l.target("water depth", depth, size, n, 1);
        }
        if self.active(Mirror) {
            l.target("mirror depth", depth, size, 1, 1);
        }
        if self.active(Refraction) {
            l.target(
                "refraction + mirror",
                hdr,
                size,
                1,
                1 + u32::from(self.active(Mirror)),
            );
            l.target("packed depth", F::Rg32Uint, size, 1, 1);
        }
        if self.active(Accumulate) {
            l.target("OIT color", hdr, size, n, 1);
            l.target("OIT coverage", F::R8Unorm, size, n, 1);
            l.target("OIT glare", hdr, size, n, 1);
        }
        if self.active(SoftDepth) {
            l.target("soft depth", depth, size, n, 1);
        }
        if parallel || self.active(Mask) {
            l.target("parallel mask", hdr, half, 1, 1);
        }
        if self.active(Snapshot) || self.active(Effects) || self.active(Lens) {
            l.target("snapshot", hdr, size, 1, 1);
        }
        if self.active(HistoryCopy) {
            l.target("VFX history", hdr, size, 1, 1);
        }
        if o.taa_enabled {
            l.target("TAA history", hdr, size, 1, 1);
        }
        if self.active(StarBlur) {
            for name in ["star ping", "star pong", "star accumulation"] {
                l.target(name, hdr, star::size(size), 1, 1);
            }
        }
        if self.active(Bloom) || self.active(Effects) {
            l.target("ping", hdr, size, 1, 1);
            l.target("pong", hdr, size, 1, 1);
        }
        l
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const HD: [u32; 2] = [1920, 1080];
    const PIXELS: u64 = 1920 * 1080;
    fn caps() -> DeviceCapabilities {
        DeviceCapabilities::new(
            ModelRenderContext::required_limits(wgpu::Limits::default()),
            wgpu::Features::empty(),
        )
    }
    fn bill(samples: u32, extra: usize) -> FrameResourceLedger {
        let mut l = FrameResourceLedger {
            effective_samples: samples,
            ..Default::default()
        };
        l.pass(Phase::Opaque, "ordinary", HD, samples, &[POST_FORMAT; 2]);
        if extra > 0 {
            l.pass(
                Phase::ScatterMrt,
                "additional MRT",
                HD,
                samples,
                &vec![POST_FORMAT; extra],
            );
        }
        l.hdr("scene", HD, samples);
        l.hdr("glare", HD, samples);
        l.target("depth", F::Depth32Float, HD, samples, 1);
        for name in ["light", "albedo", "residual", "guide"]
            .into_iter()
            .take(extra)
        {
            l.hdr(name, HD, samples);
        }
        l
    }
    #[test]
    fn decal_resolve_counts_each_sample_layer_as_a_color_attachment() {
        let mut plan = FramePlan::default();
        plan.add(Phase::DecalSeed, &[], &[]);
        plan.add(Phase::Opaque, &[], &[]);
        let options = ModelRenderOptions {
            msaa_samples: 4,
            ..Default::default()
        };
        let ledger = plan.ledger(options, HD, F::Rgba8UnormSrgb, false);
        assert_eq!(ledger.passes[2].samples, 1);
        assert_eq!(ledger.passes[2].color_bytes_per_sample, 32);
        assert_eq!(ledger.peak_bytes, PIXELS * (96 + 4 * (8 + 8 + 4 + 8)));
        let mut limits = caps();
        limits.color_bytes_per_sample = 24;
        let (effective, _, _) = frame_plan::solve(
            &limits,
            ModelRenderOptions {
                offscreen_budget_bytes: u64::MAX,
                ..options
            },
            |o| ((), plan.ledger(o, HD, F::Rgba8UnormSrgb, false)),
        )
        .unwrap();
        assert_eq!(effective.msaa_samples, 1);
    }

    #[test]
    fn hd_bills_and_co_residency_guard() {
        let ordinary = bill(4, 0);
        assert_eq!(ordinary.peak_bytes, PIXELS * 96);
        assert_eq!(ordinary.passes[0].color_bytes_per_sample, 16);
        for count in [3, 4] {
            let l = bill(4, count);
            let extra = l.peak_bytes - ordinary.peak_bytes;
            assert_eq!(extra, PIXELS * 40 * count as u64);
            assert_eq!(l.passes[1].color_bytes_per_sample, 8 * count as u32);
            assert!(
                l.targets
                    .iter()
                    .all(|t| t.first_pass == 0 && t.last_pass == 1)
            );
            eprintln!(
                "HD ordinary {:.6} extra {count} MRT {:.6} combined {:.6} MiB {l:#?}",
                ordinary.peak_mib(),
                extra as f64 / 1048576.,
                l.peak_mib()
            );
        }
        let o = ModelRenderOptions {
            msaa_samples: 4,
            ..Default::default()
        };
        let mut peaks = vec![];
        let (effective, _, l) = frame_plan::solve(&caps(), o, |o| {
            let l = bill(o.msaa_samples, 4);
            peaks.push(l.peak_mib());
            ((), l)
        })
        .unwrap();
        assert_eq!(effective.msaa_samples, 1);
        assert_eq!(peaks, [506.25, 102.83203125]);
        assert!(l.peak_bytes <= o.offscreen_budget_bytes);
        eprintln!("HD solver {peaks:?} MiB {l:#?}");
    }
    #[test]
    #[should_panic(expected = "exceeds 32")]
    fn overwide_pass() {
        bill(4, 5);
    }
    #[test]
    fn directional_array_matches_allocated_layers() {
        let mut p = FramePlan::default();
        p.add(Phase::Shadow, &[], &[]);
        for (mode, n) in [
            (ShadowCascades::Two, 2),
            (ShadowCascades::Three, 3),
            (ShadowCascades::Four, 4),
        ] {
            for (quality_tier, side) in [(QualityTier::High, 1024), (QualityTier::Medium, 512)] {
                let o = ModelRenderOptions {
                    shadows_enabled: true,
                    shadow_cascades: mode,
                    quality_tier,
                    ..Default::default()
                };
                let ledger = p.ledger(o, HD, F::Rgba8UnormSrgb, false);
                let t = ledger
                    .targets
                    .iter()
                    .find(|t| t.name == "cascades")
                    .unwrap();
                assert_eq!(t.bytes, 4 * side * side * n);
            }
        }
    }

    #[test]
    fn ambient_and_local_shadow_allocations() {
        let mut plan = FramePlan {
            point_layers: 8,
            ..Default::default()
        };
        plan.add(Phase::PointShadow, &[], &[]);
        plan.add(Phase::AmbientOcclusion, &[], &[]);
        for (ao_mode, quality_tier, bytes) in [
            (AoMode::Ssao, QualityTier::High, 8_294_400),
            (AoMode::Gtao, QualityTier::High, 7_601_640),
            (AoMode::Gtao, QualityTier::Medium, 1_900_200),
        ] {
            let o = ModelRenderOptions {
                ao_mode,
                quality_tier,
                ..Default::default()
            };
            let ledger = plan.ledger(o, HD, F::Rgba8UnormSrgb, false);
            let cost = |prefix: &str| {
                ledger
                    .targets
                    .iter()
                    .filter(|t| t.name.starts_with(prefix))
                    .map(|t| t.bytes)
                    .sum::<u64>()
            };
            assert_eq!(cost("AO "), bytes);
            assert_eq!(cost("point shadows"), 2_097_152);
        }
    }

    #[test]
    fn separate_single_sample_motion_budget() {
        let mut p = FramePlan::default();
        p.add(Phase::Motion, &[], &[]);
        p.add(Phase::AmbientOcclusion, &[], &[]);
        p.add(Phase::Opaque, &[], &[]);
        let o = ModelRenderOptions {
            ao_mode: AoMode::Gtao,
            ao_temporal: true,
            taa_enabled: true,
            msaa_samples: 4,
            ..Default::default()
        };
        let (effective, _, l) = frame_plan::solve(&caps(), o, |o| {
            ((), p.ledger(o, HD, F::Rgba8UnormSrgb, false))
        })
        .unwrap();
        assert_eq!(effective.msaa_samples, 1);
        assert_eq!(l.passes[0].color_bytes_per_sample, 6);
        for (name, bpp) in [
            ("velocity", 4),
            ("motion depth", 4),
            ("previous motion depth", 4),
            ("expected previous Z", 2),
            ("AO history", 1),
            ("TAA history", 8),
        ] {
            let t = l.targets.iter().find(|t| t.name == name).unwrap();
            assert_eq!(t.bytes, PIXELS * bpp);
            assert_eq!(t.samples, 1);
        }
        let legacy = ModelRenderOptions {
            taa_camera_only: true,
            ao_temporal: false,
            ..effective
        };
        assert!(!legacy.needs_motion());
        assert!(
            !ModelRenderOptions {
                ao_mode: AoMode::Gtao,
                ..Default::default()
            }
            .needs_motion()
        );
    }

    #[test]
    fn tiers_taa_and_mandatory_floor() {
        use QualityTier::*;
        let caps = caps();
        eprintln!("Requested capabilities {caps:?}");
        assert_eq!(caps.sample_counts, [1, 4]);
        assert!(!caps.compute);
        assert_eq!(
            (
                caps.sampled_textures,
                caps.samplers,
                caps.storage_buffers,
                caps.storage_textures
            ),
            (16, 16, 4, 2)
        );
        let evaluate = |o: ModelRenderOptions| {
            let mut p = FramePlan::default();
            if o.ao_mode != AoMode::Off {
                p.add(Phase::AmbientOcclusion, &[], &[]);
            }
            p.add(Phase::Opaque, &[], &[]);
            if o.skin_screen_diffusion {
                p.add(Phase::ScatterMrt, &[], &[]);
                p.add(Phase::Diffusion, &[], &[]);
            }
            if o.bloom {
                p.add(Phase::Bloom, &[], &[]);
            }
            if o.taa_enabled {
                p.add(Phase::Lens, &[], &[]);
            }
            p.add(Phase::Compose, &[], &[]);
            ((), p.ledger(o, HD, F::Rgba8UnormSrgb, false))
        };
        let o = ModelRenderOptions {
            msaa_samples: 4,
            ao_mode: AoMode::Ssao,
            ..Default::default()
        };
        let mut order = vec![];
        let (low, _, ledger) = frame_plan::solve(
            &caps,
            ModelRenderOptions {
                offscreen_budget_bytes: PIXELS * 20,
                ..o
            },
            |o| {
                order.push((o.quality_tier, o.msaa_samples, visibility::ao_size(HD, o)));
                evaluate(o)
            },
        )
        .unwrap();
        assert_eq!(
            order,
            [
                (High, 4, Some([960, 540])),
                (High, 1, Some([960, 540])),
                (Medium, 1, Some([480, 270])),
                (Low, 1, None)
            ]
        );
        assert_eq!(ledger.peak_bytes, PIXELS * 20);
        assert!(!low.skin_screen_diffusion && !low.bloom);
        assert!(
            frame_plan::solve(
                &caps,
                ModelRenderOptions {
                    offscreen_budget_bytes: PIXELS * 20 - 1,
                    ..o
                },
                evaluate
            )
            .is_err()
        );
        let (without_history, _, ledger) = frame_plan::solve(
            &caps,
            ModelRenderOptions {
                taa_enabled: true,
                offscreen_budget_bytes: PIXELS * 20,
                ..o
            },
            evaluate,
        )
        .unwrap();
        assert!(!without_history.taa_enabled);
        assert_eq!(ledger.peak_bytes, PIXELS * 20);
        for (tier, taa, samples) in [
            (Auto, false, 4),
            (High, true, 1),
            (Medium, false, 1),
            (Low, false, 1),
        ] {
            let (_, _, l) = frame_plan::solve(
                &caps,
                ModelRenderOptions {
                    quality_tier: tier,
                    taa_enabled: taa,
                    offscreen_budget_bytes: u64::MAX,
                    ..o
                },
                evaluate,
            )
            .unwrap();
            assert_eq!(l.effective_samples, samples);
            assert_eq!(l.targets.iter().any(|t| t.name == "TAA history"), taa);
            assert!(!taa || l.targets.iter().all(|t| t.samples == 1));
            eprintln!(
                "HD preset {tier:?}, TAA {taa}: {:.6} MiB {l:#?}",
                l.peak_mib()
            );
        }
    }
    #[test]
    fn neutral_host_abi() {
        let o = ModelRenderOptions::default();
        assert_eq!(o.output_color_mode, OutputColorMode::LegacySrgb);
        assert_eq!(o.quality_tier, QualityTier::Auto);
        assert_eq!(o.offscreen_budget_bytes, 256 << 20);
        assert_eq!(
            (
                o.gamma_slider,
                o.wetness,
                o.auto_exposure,
                o.color_vision_filter
            ),
            (50, 0., false, None)
        );
        let i = InstanceOptics::default();
        assert_eq!(i.dynamic_emissive_multiplier, [1.; 4]);
        assert_eq!(
            (i.rain_wetness, i.water_wetness, i.waterline_height),
            (0., 0., 0.)
        );
        assert!(!i.waterline_enabled && !i.visor_enabled);
        assert_eq!(
            (i.race_id, i.camera_fill, i.probe_mode),
            (None, None, ProbeMode::Scene)
        );
        assert_eq!(std::mem::size_of::<CameraUniform>(), 3232);
        assert_eq!(std::mem::size_of::<PostUniform>(), 48);
    }
}
