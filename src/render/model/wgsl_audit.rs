//! Static WGSL inventory and uniformity anti-pattern checks for all compiled
//! `OUT_DIR/*.wgsl` shader artifacts.
//!
//! Native `wgpu::naga` does not implement full W3C WGSL uniformity analysis, so
//! these CPU-only checks serve as a fast guard inside `cargo test` and
//! `nix flake check`, while `scripts/check-webgpu-wgsl.mjs` provides full
//! browser WebGPU (Chromium Dawn/Tint) validation before release.

use std::collections::BTreeSet;
use std::path::Path;

const COMPILED_WGSL_SHADERS: &[(&str, &str)] = &[
    (
        "decal_material_resolve.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/decal_material_resolve.wgsl")),
    ),
    (
        "lens_1x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/lens_1x.wgsl")),
    ),
    (
        "lens_4x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/lens_4x.wgsl")),
    ),
    (
        "sky.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/sky.wgsl")),
    ),
    (
        "oit.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/oit.wgsl")),
    ),
    (
        "postprocess.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl")),
    ),
    (
        "refraction_depth.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/refraction_depth.wgsl")),
    ),
    (
        "ssao.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ssao.wgsl")),
    ),
    (
        "sss_1x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/sss_1x.wgsl")),
    ),
    (
        "sss_4x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/sss_4x.wgsl")),
    ),
    (
        "fur_1x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/fur_1x.wgsl")),
    ),
    (
        "fur_4x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/fur_4x.wgsl")),
    ),
    (
        "vertical_fog.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/vertical_fog.wgsl")),
    ),
    (
        "vfx.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/vfx.wgsl")),
    ),
    (
        "vfx_decal_1x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_1x.wgsl")),
    ),
    (
        "vfx_decal_4x.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_4x.wgsl")),
    ),
];

const MATERIAL_SHADERS: &[(&str, &str)] =
    include!(concat!(env!("OUT_DIR"), "/material_inventory.rs"));
fn shaders() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    COMPILED_WGSL_SHADERS.iter().chain(MATERIAL_SHADERS)
}
const IMPLICIT_DERIVATIVE_BUILTINS: &[&str] = &[
    "dpdx",
    "dpdxCoarse",
    "dpdxFine",
    "dpdy",
    "dpdyCoarse",
    "dpdyFine",
    "fwidth",
    "fwidthCoarse",
    "fwidthFine",
    "textureSample",
    "textureSampleBias",
    "textureSampleCompare",
];

fn extract_build_rs_artifacts(source: &str) -> BTreeSet<String> {
    let mut artifacts = BTreeSet::new();
    for line in source.lines() {
        if let Some(pos) = line.find("build_artifact(") {
            let tail = &line[pos..];
            if let Some(comma) = tail.find(',') {
                let arg = tail[comma + 1..].trim();
                if let Some(rest) = arg.strip_prefix('"')
                    && let Some(end) = rest.find('"')
                {
                    artifacts.insert(format!("{}.wgsl", &rest[..end]));
                }
            }
        }
        // Match tuple array items such as `(false, "lens_1x"), (true, "lens_4x")`.
        let mut rest = line;
        while let Some(idx) = rest.find('(') {
            rest = &rest[idx + 1..];
            let trimmed = rest.trim_start();
            let after_bool = trimmed
                .strip_prefix("false")
                .or_else(|| trimmed.strip_prefix("true"));
            if let Some(after_bool) = after_bool {
                let after_comma = after_bool.trim_start().strip_prefix(',');
                if let Some(after_comma) = after_comma
                    && let Some(after_quote) = after_comma.trim_start().strip_prefix('"')
                    && let Some(end) = after_quote.find('"')
                {
                    artifacts.insert(format!("{}.wgsl", &after_quote[..end]));
                }
            }
        }
    }
    artifacts
}

fn strip_wgsl_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut block_depth = 0usize;
    while i < bytes.len() {
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_depth += 1;
                i += 2;
                continue;
            }
            if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_depth -= 1;
                i += 2;
                continue;
            }
            if bytes[i] == b'\n' {
                out.push('\n');
            } else {
                out.push(' ');
            }
            i += 1;
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_depth = 1;
            i += 2;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Find any WGSL statement/condition where an implicit-derivative builtin call
/// (`fwidth`, `dpdx`, `dpdy`, `textureSample`, `textureSampleBias`,
/// `textureSampleCompare`) appears after a short-circuit `&&` or `||` operator.
///
/// Even when the surrounding block is uniform, placing a derivative builtin on
/// the right-hand side of a short-circuit boolean expression whose left-hand
/// side depends on non-uniform fragment data violates W3C WGSL uniformity rules
/// and is rejected by browser WebGPU (Dawn/Tint).
fn find_short_circuit_derivative_calls(wgsl: &str) -> Vec<(usize, String, String)> {
    let cleaned = strip_wgsl_comments(wgsl);
    let mut hits = Vec::new();
    let mut line_num = 1usize;
    let mut stmt = String::new();
    let mut stmt_start_line = 1usize;

    let mut check_stmt = |text: &str, start_line: usize| {
        let mut short_circuit_pos = None;
        let bytes = text.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            if (bytes[i] == b'&' && bytes[i + 1] == b'&')
                || (bytes[i] == b'|' && bytes[i + 1] == b'|')
            {
                short_circuit_pos = Some(i);
                break;
            }
            i += 1;
        }
        let Some(op_pos) = short_circuit_pos else {
            return;
        };
        let rhs = &text[op_pos + 2..];
        let rhs_bytes = rhs.as_bytes();
        for &builtin in IMPLICIT_DERIVATIVE_BUILTINS {
            let mut search_from = 0;
            while let Some(rel) = rhs[search_from..].find(builtin) {
                let start = search_from + rel;
                let end = start + builtin.len();
                let before_ok = start == 0 || !is_ident_char(rhs_bytes[start - 1]);
                let after = rhs[end..].trim_start();
                if before_ok && after.starts_with('(') {
                    let snippet = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    hits.push((start_line, builtin.to_owned(), snippet));
                    break;
                }
                search_from = end;
            }
        }
    };

    for ch in cleaned.chars() {
        if matches!(ch, ';' | '{' | '}') {
            if !stmt.trim().is_empty() {
                check_stmt(&stmt, stmt_start_line);
            }
            stmt.clear();
            stmt_start_line = line_num;
        } else {
            if stmt.trim().is_empty() && !ch.is_whitespace() {
                stmt_start_line = line_num;
            }
            stmt.push(ch);
        }
        if ch == '\n' {
            line_num += 1;
        }
    }
    if !stmt.trim().is_empty() {
        check_stmt(&stmt, stmt_start_line);
    }
    hits
}

#[test]
fn compiled_shader_inventory_matches_build_rs() {
    let build_rs = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("build.rs"))
        .expect("build.rs must be readable");
    let mut expected = extract_build_rs_artifacts(&build_rs);
    expected.insert("vertical_fog.wgsl".into());
    expected.extend(["fur_1x.wgsl".into(), "fur_4x.wgsl".into()]);
    expected.extend(
        include_str!(concat!(env!("OUT_DIR"), "/materials.txt"))
            .lines()
            .map(str::to_owned),
    );
    let actual: BTreeSet<String> = shaders().map(|(name, _)| (*name).to_owned()).collect();
    assert_eq!(
        actual, expected,
        "COMPILED_WGSL_SHADERS in wgsl_audit.rs must match every artifact compiled by build.rs"
    );
}

// Column-wise maxima across independently validated stages, never a sum of passes.
#[derive(Default)]
struct Peaks([u32; 5]);
impl Peaks {
    fn record(&mut self, name: &str, row: [u32; 5]) {
        let limits = super::ModelRenderContext::required_limits(wgpu::Limits::default());
        let caps = [
            limits.max_sampled_textures_per_shader_stage,
            limits.max_samplers_per_shader_stage,
            limits.max_storage_buffers_per_shader_stage,
            limits.max_storage_textures_per_shader_stage,
            14,
        ];
        assert_eq!(caps, [16, 16, 4, 2, 14]);
        for ((peak, value), limit) in self.0.iter_mut().zip(row).zip(caps) {
            assert!(value <= limit, "{name} exceeds {caps:?}: {row:?}");
            *peak = (*peak).max(value);
        }
    }
    fn report(&self, name: &str) {
        eprintln!(
            "{name} PEAK [sampled, samplers, storage buffers, storage textures, locations] {:?}",
            self.0
        );
    }
}

#[test]
#[should_panic(expected = "exceeds")]
fn reject_third_storage_texture() {
    Peaks::default().record("third storage texture", [0, 0, 0, 3, 0]);
}

#[test]
fn all_compiled_wgsl_parse_and_validate_with_naga() {
    let mut validator = wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    );
    let mut peaks = Peaks::default();
    for (name, source) in shaders() {
        let module = wgpu::naga::front::wgsl::parse_str(source).unwrap_or_else(|err| {
            panic!("{name}: WGSL parse failed:\n{}", err.emit_to_string(source))
        });
        let info = validator.validate(&module).unwrap_or_else(|err| {
            panic!(
                "{name}: naga validation failed:\n{}",
                err.emit_to_string(source)
            )
        });
        check_webgpu_limits(name, &module, &info, &mut peaks);
    }
    peaks.report("Naga Reachable Entry Points");
}

#[test]
fn no_implicit_derivative_builtins_on_short_circuit_rhs() {
    let mut violations = Vec::new();
    for (name, source) in shaders() {
        for (line, builtin, snippet) in find_short_circuit_derivative_calls(source) {
            violations.push(format!(
                "{name}:{line}: `{builtin}` on RHS of short-circuit operator: {snippet}"
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "Found implicit-derivative builtins on the RHS of short-circuit `&&`/`||` (hoist into a uniform `let` first):\n{}",
        violations.join("\n")
    );
}

#[test]
fn short_circuit_derivative_scanner_catches_v020_fwidth_regression() {
    let buggy = r#"
        if material.draw_role_params.w > 0.5 {
            let inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)) && any(fwidth(uv) > vec2<f32>(0.0));
        }
    "#;
    let hits = find_short_circuit_derivative_calls(buggy);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].1, "fwidth");

    let fixed = r#"
        if material.draw_role_params.w > 0.5 {
            let has_uv_span = any(fwidth(uv) > vec2<f32>(0.0));
            let inside = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0)) && has_uv_span;
        }
    "#;
    assert!(find_short_circuit_derivative_calls(fixed).is_empty());
}

fn locations(module: &wgpu::naga::Module, entry: &wgpu::naga::EntryPoint) -> usize {
    use wgpu::naga::{Binding, ShaderStage, TypeInner};
    let mut varyings = 0;
    let mut count = |ty, binding: &Option<Binding>| {
        if let TypeInner::Struct { ref members, .. } = module.types[ty].inner {
            varyings += members
                .iter()
                .filter(|m| matches!(m.binding, Some(Binding::Location { .. })))
                .count();
        } else if matches!(binding, Some(Binding::Location { .. })) {
            varyings += 1;
        }
    };
    match entry.stage {
        ShaderStage::Vertex => {
            if let Some(result) = &entry.function.result {
                count(result.ty, &result.binding);
            }
        }
        ShaderStage::Fragment => {
            for arg in &entry.function.arguments {
                count(arg.ty, &arg.binding);
            }
        }
        _ => {}
    }
    varyings
}

// Count only resources reachable from the entry point. The model module shares
// declarations across independent pipelines with different group 3 layouts.
fn check_webgpu_limits(
    name: &str,
    module: &wgpu::naga::Module,
    info: &wgpu::naga::valid::ModuleInfo,
    peaks: &mut Peaks,
) {
    use wgpu::naga::{ImageClass, TypeInner};
    for (index, entry) in module.entry_points.iter().enumerate() {
        let usage = info.get_entry_point(index);
        let mut by_group = [[0u32; 4]; 4];
        let mut buffers = 0;
        let (mut sampled, mut samplers, mut storage, mut groups) = (0, 0, 0, 0);
        for (handle, global) in module.global_variables.iter() {
            let Some(binding) = &global.binding else {
                continue;
            };
            if usage[handle].is_empty() {
                continue;
            }
            groups = groups.max(binding.group + 1);
            let counts = &mut by_group[binding.group as usize];
            if matches!(global.space, wgpu::naga::AddressSpace::Storage { .. }) {
                buffers += 1;
                counts[3] += 1;
            }
            match module.types[global.ty].inner {
                TypeInner::Image {
                    class: ImageClass::Storage { .. },
                    ..
                } => {
                    storage += 1;
                    counts[2] += 1
                }
                TypeInner::Image { .. } => {
                    sampled += 1;
                    counts[0] += 1
                }
                TypeInner::Sampler { .. } => {
                    samplers += 1;
                    counts[1] += 1
                }
                _ => {}
            }
        }
        let varyings = locations(module, entry);
        let slots = [sampled, samplers, storage, groups, varyings as u32];
        let (functions, expressions) = reachable_counts(module, &entry.function);
        eprintln!(
            "NAGA {name} {} {slots:?} storage buffers {buffers} groups {by_group:?} calls {functions} expressions {expressions}",
            entry.name
        );
        assert!(buffers <= 4, "{name} uses {buffers} storage buffers");
        if name.starts_with("model_") {
            let strand = name.starts_with("model_organic")
                || name.starts_with("model_iris")
                || name.starts_with("model_skinaura");
            assert!(varyings <= 12 + usize::from(strand) + usize::from(name.contains("_debug")));
            assert!(sampled <= 16 && samplers <= 6 && storage <= 2 && buffers <= 3);
            if entry.name == "fs_main"
                && matches!(
                    name,
                    "model_characterpbr_debug.wgsl" | "model_stockings.wgsl"
                )
            {
                assert_eq!(by_group.map(|g| g[0]), [4, 9, 2, 1]);
                assert_eq!(
                    by_group[1][3],
                    if name == "model_stockings.wgsl" { 1 } else { 2 }
                );
                assert_eq!(by_group[2][3], 1); // Instance optics and joint palette.
            }
        }
        assert!(groups <= 4);
        peaks.record(name, [sampled, samplers, buffers, storage, varyings as u32]);
    }
}

#[test]
fn static_noise_is_separate_from_camera_uploads() {
    use super::{CLIENT_BG_NOISE, CameraUniform};
    assert_eq!(std::mem::size_of::<CameraUniform>(), 3232);
    assert_eq!(std::mem::size_of_val(&CLIENT_BG_NOISE), 2048);
    let module = wgpu::naga::front::wgsl::parse_str(include_str!(concat!(
        env!("OUT_DIR"),
        "/model_bg.wgsl"
    )))
    .unwrap();
    let noise = module
        .global_variables
        .iter()
        .find(|(_, v)| v.name.as_deref() == Some("bg_noise_table"))
        .unwrap()
        .1;
    assert_eq!(noise.space, wgpu::naga::AddressSpace::Uniform);
    assert_eq!(
        noise.binding,
        Some(wgpu::naga::ResourceBinding {
            group: 0,
            binding: 5
        })
    );
}

#[test]
fn scattering_mrt_budget() {
    for (_, source) in shaders().filter(|(_, source)| source.contains("fn fs_scatter(")) {
        let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
        for name in ["fs_scatter", "fs_scatter_decal"] {
            let entry = module.entry_points.iter().find(|e| e.name == name).unwrap();
            let result = entry.function.result.as_ref().unwrap();
            let wgpu::naga::TypeInner::Struct { members, .. } = &module.types[result.ty].inner
            else {
                panic!()
            };
            assert_eq!(members.len(), 4);
            assert!(
                members.len() * super::POST_FORMAT.block_copy_size(None).unwrap() as usize <= 32
            );
        }
    }
}

fn reachable_counts(module: &wgpu::naga::Module, entry: &wgpu::naga::Function) -> (usize, usize) {
    use wgpu::naga::{Block, Function, Handle, Module, Statement};
    fn visit(module: &Module, block: &Block, seen: &mut BTreeSet<Handle<Function>>) {
        for statement in block.iter() {
            match statement {
                Statement::Call { function, .. } if seen.insert(*function) => {
                    visit(module, &module.functions[*function].body, seen)
                }
                Statement::Block(inner) => visit(module, inner, seen),
                Statement::If { accept, reject, .. } => {
                    visit(module, accept, seen);
                    visit(module, reject, seen);
                }
                Statement::Switch { cases, .. } => {
                    for case in cases {
                        visit(module, &case.body, seen);
                    }
                }
                Statement::Loop {
                    body, continuing, ..
                } => {
                    visit(module, body, seen);
                    visit(module, continuing, seen);
                }
                _ => (),
            }
        }
    }
    let mut seen = BTreeSet::new();
    visit(module, &entry.body, &mut seen);
    (
        1 + seen.len(),
        entry.expressions.len()
            + seen
                .iter()
                .map(|&f| module.functions[f].expressions.len())
                .sum::<usize>(),
    )
}

// Device limits apply to every visible layout entry, including bindings a particular entry point never reads.
fn layout_counts(
    kind: Option<super::MaterialLayoutKind>,
    groups: &[Vec<wgpu::BindGroupLayoutEntry>; 4],
    stage: wgpu::ShaderStages,
) -> [[usize; 4]; 4] {
    use super::MaterialLayoutKind as L;
    use wgpu::BindingType as Type;
    let counts = groups.each_ref().map(|entries| {
        let mut count = [0; 4];
        for e in entries.iter().filter(|e| e.visibility.contains(stage)) {
            let i = match e.ty {
                Type::Texture { .. } => 0,
                Type::Sampler(_) => 1,
                Type::StorageTexture { .. } => 2,
                Type::Buffer {
                    ty: wgpu::BufferBindingType::Storage { .. },
                    ..
                } => 3,
                _ => continue,
            };
            count[i] += 1;
        }
        count
    });
    let limit = match kind {
        None => 16,
        Some(kind) => match kind {
            L::OpticalWater => 12,
            L::OpticalCrystal => 13,
            L::SpecialLightShaft => 9,
            _ => 16,
        },
    };
    for (i, limit) in [limit, 10, 2, 3].into_iter().enumerate() {
        assert!(
            counts.iter().map(|g| g[i]).sum::<usize>() <= limit,
            "{kind:?} {stage:?} {counts:?}"
        );
    }
    counts
}

#[test]
fn material_layout_budgets_and_semantic_varyings() {
    use super::MaterialLayoutKind as L;
    assert_eq!(MATERIAL_SHADERS.len(), 32);
    use wgpu::naga::{Binding, TypeInner};
    let mut peaks = Peaks::default();
    let mut record =
        |label: &str, kind, groups: &[Vec<wgpu::BindGroupLayoutEntry>; 4], locations: u32| {
            for stage in [wgpu::ShaderStages::VERTEX, wgpu::ShaderStages::FRAGMENT] {
                let counts = layout_counts(kind, groups, stage);
                let total = |i: usize| counts.iter().map(|g| g[i] as u32).sum();
                let row = [total(0), total(1), total(3), total(2), locations];
                eprintln!("PIPELINE {kind:?} {label} {stage:?} {row:?}");
                peaks.record(label, row);
            }
        };
    for (name, groups) in super::context::auxiliary_layouts() {
        let shader = match name {
            "VFX" | "VFX soft" => "vfx.wgsl",
            "VFX decal" => "vfx_decal_1x.wgsl",
            "post" | "graded compose" | "color filter compose" => "postprocess.wgsl",
            "sky" => "sky.wgsl",
            "refraction depth" => "refraction_depth.wgsl",
            "temporal AO" => "ssao.wgsl",
            "lens" => "lens_1x.wgsl",
            "fur" => "fur_1x.wgsl",
            "sss" => "sss_1x.wgsl",
            _ => unreachable!(),
        };
        let (_, source) = shaders().find(|(n, _)| *n == shader).unwrap();
        let module = wgpu::naga::front::wgsl::parse_str(source).unwrap();
        let varyings = module
            .entry_points
            .iter()
            .map(|ep| locations(&module, ep))
            .max()
            .unwrap();
        record(name, None, &groups, varyings as u32);
    }
    let mut meanings = std::collections::BTreeMap::new();
    for &kind in L::ALL {
        let slots = kind.bindings();

        for debug in [false, true] {
            let shader = kind.source(debug);
            let module = wgpu::naga::front::wgsl::parse_str(shader).unwrap();
            let mut bytes = 0;
            for (_, g) in module.global_variables.iter() {
                let Some(binding) = &g.binding else { continue };
                if binding.group != 1 {
                    continue;
                }
                let id = binding.binding;
                assert!(slots.contains(&id), "{kind:?} {id} {:?}", g.name);
                let name = g.name.as_deref().unwrap();
                assert_eq!(meanings.entry(id).or_insert_with(|| name.to_owned()), name);
                if id == 13 {
                    assert_eq!(
                        g.space,
                        wgpu::naga::AddressSpace::Storage {
                            access: wgpu::naga::StorageAccess::LOAD
                        }
                    );
                }
                if id == 0
                    && let TypeInner::Struct { span, .. } = module.types[g.ty].inner
                {
                    bytes = span;
                }
            }
            let info = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
            for (index, ep) in module.entry_points.iter().enumerate() {
                if ep.stage != wgpu::naga::ShaderStage::Fragment {
                    continue;
                }
                let groups = super::context::pipeline_entries(kind, &ep.name);
                record(&ep.name, Some(kind), &groups, locations(&module, ep) as u32);
                let counts = layout_counts(Some(kind), &groups, wgpu::ShaderStages::FRAGMENT);
                let usage = info.get_entry_point(index);
                for (handle, global) in module.global_variables.iter() {
                    if let Some(binding) = global.binding
                        && !usage[handle].is_empty()
                    {
                        assert!(
                            groups[binding.group as usize]
                                .iter()
                                .any(|e| e.binding == binding.binding
                                    && e.visibility.contains(wgpu::ShaderStages::FRAGMENT)),
                            "{kind:?} {} {binding:?} {counts:?}",
                            ep.name
                        );
                    }
                }
            }
            let type_bytes = match kind {
                L::CharacterPbr(_) => 32 * 48,
                L::CharacterOrganic(_) => 48,
                _ => 0,
            };
            assert!((16..1552).contains(&(bytes - type_bytes)));
            let vertex = module
                .entry_points
                .iter()
                .find(|e| e.name == "vs_main")
                .unwrap();
            let TypeInner::Struct { members, .. } =
                &module.types[vertex.function.result.as_ref().unwrap().ty].inner
            else {
                panic!()
            };
            let names = members
                .iter()
                .filter(|m| matches!(m.binding, Some(Binding::Location { .. })))
                .map(|m| m.name.as_deref().unwrap())
                .collect::<Vec<_>>();
            assert!(
                !names.contains(&"flow0")
                    && !names.contains(&"flow1")
                    && !shader.contains("debug_flow")
            );
            assert_eq!(
                names.contains(&"debug_attribute"),
                debug && kind != L::VerticalFog
            );
            if debug {
                continue;
            }
            assert!(
                (4..=12)
                    .contains(&(names.len() - usize::from(matches!(kind, L::CharacterOrganic(_)))))
            );
            let expected: &[&str] = match kind {
                L::CharacterStockings => &["underlay_frame", "underlay_color"],
                L::CharacterOrganic(_) => &[
                    "face_paint_uv",
                    "wrinkle_weights",
                    "wrinkle_weights_extra",
                    "strand",
                ],
                L::OpticalWater => &["water_column"],
                L::OpticalCrystal => &["crystal_emission", "crystal_gain"],
                L::SpecialLightShaft => {
                    assert_eq!(names.len(), 4);
                    &["uv0", "uv1", "color", "modulation"]
                }
                _ => &[],
            };
            for attr in expected {
                assert!(names.contains(attr));
            }
            let entry = match kind {
                L::SpecialLightShaft => "fs_lightshaft",
                L::VerticalFog => "fs_vertical_fog",
                L::OpticalWater | L::OpticalGlass => "fs_refract",
                _ => "fs_main",
            };
            let groups = super::context::pipeline_entries(kind, entry);
            let vs = layout_counts(Some(kind), &groups, wgpu::ShaderStages::VERTEX);
            let fs = layout_counts(Some(kind), &groups, wgpu::ShaderStages::FRAGMENT);
            assert_eq!(vs[0], [1, 1, 0, 0]);
            if matches!(kind, L::CharacterPbr(_) | L::CharacterStockings) {
                assert_eq!(fs.map(|g| g[0]), [4, 9, 2, 1]);
                let crest = usize::from(matches!(kind, L::CharacterPbr(_)));
                assert_eq!(fs.map(|g| g[3]), [0, 1 + crest, 1, 0]);
            }
            let textures = fs[1][0];
            let peak: usize = fs.iter().map(|g| g[0]).sum();
            eprintln!("LAYOUT {kind:?} VS {vs:?} FS {fs:?}");
            let fragment = module
                .entry_points
                .iter()
                .find(|e| e.name == entry)
                .unwrap();
            let (functions, expressions) = reachable_counts(&module, &fragment.function);
            eprintln!(
                "BUDGET | {kind:?} | {entry} | {textures} | {peak} | {} | {bytes} | {functions} | {expressions} | {slots:?} | {names:?} |",
                names.len()
            );
        }
    }
    peaks.report("Pipeline Layout");
    eprintln!("SEMANTICS {meanings:?}");
}
