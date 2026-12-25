//! Build-time WESL shader compilation, deterministic canonicalization,
//! safe WGSL minification, and AST-deduplicated deflate packing.
//!
//! Compiles `shaders/*.wesl` into:
//! 1. Deterministic plain WGSL artifacts in `OUT_DIR/*.wgsl` (for unit tests,
//!    static Naga auditing, and Dawn/Tint validation).
//! 2. A compact deduplicated + raw-deflate packed shader bundle
//!    (`OUT_DIR/shader_pack.bin` + `OUT_DIR/shader_pack.rs`) loaded lazily at
//!    runtime by `src/render/model/shaders.rs`.

use flate2::Compression;
use flate2::write::DeflateEncoder;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use wesl::syntax::{DeclarationKind, GlobalDeclaration, TranslationUnit};

fn out_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("OUT_DIR").unwrap())
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Maps `(decl_kind_tag, ident_name)` to its original `(module_path, decl_index)`
/// across `shaders/**/*.wesl` so canonicalization fixes WESL's non-deterministic
/// `HashSet<Ident>` module assembly order while preserving exact intra-module
/// source declaration order.
struct SourceOrderIndex {
    /// Map from `ident_name` -> sorted list of `(module_name, decl_index)`
    locations: BTreeMap<String, Vec<(String, usize)>>,
}

impl SourceOrderIndex {
    fn scan(root_dir: &Path) -> Self {
        let mut files = Vec::new();
        fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
            let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
            entries.sort();
            for path in entries {
                if path.is_dir() {
                    walk(&path, base, out);
                } else if path.extension().and_then(|s| s.to_str()) == Some("wesl") {
                    let rel = path
                        .strip_prefix(base)
                        .unwrap()
                        .with_extension("")
                        .to_string_lossy()
                        .replace('/', "::");
                    out.push((format!("package::{rel}"), path));
                }
            }
        }
        walk(root_dir, root_dir, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let mut locations: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
        for (module_name, path) in files {
            let src = strip_wgsl_comments(&fs::read_to_string(&path).unwrap());
            let mut decl_idx = 0usize;
            let mut brace_depth = 0usize;
            let bytes = src.as_bytes();
            let mut i = 0usize;
            while i < bytes.len() {
                match bytes[i] {
                    b'{' => {
                        brace_depth += 1;
                        i += 1;
                    }
                    b'}' => {
                        brace_depth = brace_depth.saturating_sub(1);
                        i += 1;
                    }
                    b if brace_depth == 0 && is_ident_start(b) => {
                        let start = i;
                        i += 1;
                        while i < bytes.len() && is_ident_continue(bytes[i]) {
                            i += 1;
                        }
                        let kw = &src[start..i];
                        if matches!(kw, "fn" | "struct" | "alias" | "const" | "override" | "var") {
                            let mut j = i;
                            // Skip optional `var<address_space, access>` template list.
                            if kw == "var" {
                                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                                    j += 1;
                                }
                                if j < bytes.len() && bytes[j] == b'<' {
                                    let mut angle = 1usize;
                                    j += 1;
                                    while j < bytes.len() && angle > 0 {
                                        if bytes[j] == b'<' {
                                            angle += 1;
                                        } else if bytes[j] == b'>' {
                                            angle -= 1;
                                        }
                                        j += 1;
                                    }
                                }
                            }
                            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                                j += 1;
                            }
                            if j < bytes.len() && is_ident_start(bytes[j]) {
                                let id_start = j;
                                j += 1;
                                while j < bytes.len() && is_ident_continue(bytes[j]) {
                                    j += 1;
                                }
                                let ident = src[id_start..j].to_owned();
                                locations
                                    .entry(ident)
                                    .or_default()
                                    .push((module_name.clone(), decl_idx));
                                decl_idx += 1;
                                i = j;
                            }
                        }
                    }
                    _ => i += 1,
                }
            }
        }
        Self { locations }
    }

    fn key(&self, root_module: &str, ident: &str) -> (u8, String, usize) {
        let lookup = if ident.ends_with("Uniform") {
            "Material"
        } else {
            ident
        };
        if let Some(entries) = self.locations.get(lookup) {
            if let Some((m, idx)) = entries.iter().find(|(m, _)| m == root_module) {
                return (0, m.clone(), *idx);
            }
            let (m, idx) = &entries[0];
            // Preserve the natural call-chain order (`surface` -> `shading` -> `lighting`)
            // expected by section-slicing shader tests while staying 100% deterministic.
            let group = match m.as_str() {
                "package::surface" => 1,
                "package::shading" => 2,
                "package::lighting" => 3,
                _ => 4,
            };
            return (group, m.clone(), *idx);
        }
        (5, String::new(), usize::MAX)
    }
}

/// Strip WGSL `//` line comments and nested `/* ... */` block comments.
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
                out.push(' ');
                continue;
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

/// Safely minify a single WGSL item (directive or top-level declaration) by
/// removing comments, blank lines, and redundant horizontal whitespace while
/// keeping a single leading space for lines inside brace blocks (so only
/// top-level closing `}` sits at column 0) and preserving single spaces around
/// tokens/operators.
fn minify_wgsl_item(src: &str) -> String {
    let cleaned = strip_wgsl_comments(src);
    let mut out = String::with_capacity(cleaned.len());
    let mut depth = 0usize;
    for line in cleaned.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let leading_closes = trimmed.bytes().take_while(|&b| b == b'}').count();
        let line_depth = depth.saturating_sub(leading_closes);
        if !out.is_empty() {
            out.push('\n');
        }
        if line_depth > 0 {
            out.push(' ');
        }
        let mut prev_space = false;
        for ch in trimmed.chars() {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth = depth.saturating_sub(1);
            }
            if ch.is_ascii_whitespace() {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(ch);
                prev_space = false;
            }
        }
    }
    out
}

/// Canonicalize top-level WGSL directives and declarations into a strictly
/// deterministic order independent of WESL's internal `HashSet<Ident>`
/// iteration order (which hashes `Arc` pointer addresses).
///
/// Orders the root module first, then imported modules in alphabetical module
/// path order, while preserving exact intra-module declaration order from
/// `shaders/**/*.wesl`. Never alters bindings, struct member layouts, function
/// bodies, or shader semantics.
fn canonicalize_translation_unit(
    tu: &mut TranslationUnit,
    root_module: &str,
    source_order: &SourceOrderIndex,
) {
    tu.global_directives.sort_by_cached_key(|d| d.to_string());
    tu.global_directives
        .dedup_by(|a, b| a.to_string() == b.to_string());

    tu.global_declarations
        .retain(|d| !matches!(d.node(), GlobalDeclaration::Void));

    tu.global_declarations.sort_by_cached_key(|decl| {
        let (rank, ident) = match decl.node() {
            GlobalDeclaration::TypeAlias(t) => (0u8, t.ident.to_string()),
            GlobalDeclaration::Struct(s) => (1u8, s.ident.to_string()),
            GlobalDeclaration::Declaration(d) => match d.kind {
                DeclarationKind::Const => (2u8, d.ident.to_string()),
                DeclarationKind::Override => (3u8, d.ident.to_string()),
                _ => (4u8, d.ident.to_string()),
            },
            GlobalDeclaration::Function(f) => (5u8, f.ident.to_string()),
            GlobalDeclaration::ConstAssert(_) => (6u8, String::new()),
            _ => (7u8, String::new()),
        };
        let loc = source_order.key(root_module, &ident);
        (loc, rank, ident, decl.to_string())
    });
}

/// AST-level deduplicating packer for all 48 compiled WGSL shaders.
///
/// Unique minified top-level items (directives + global declarations) are sorted
/// by `(ident_key, minified_source)` so that near-identical variants of the same
/// function (`fs_main`, `vs_main`, etc.) sit adjacent within deflate's 32 KiB
/// sliding window, compressing 4.05 MB of raw WGSL down to ~69 KB.
struct ShaderPacker {
    /// Map from `artifact_name` -> list of `(ident_key, minified_item)`
    shaders: BTreeMap<String, Vec<(String, String)>>,
}

impl ShaderPacker {
    fn new() -> Self {
        Self {
            shaders: BTreeMap::new(),
        }
    }

    fn record(&mut self, artifact: &str, tu: &TranslationUnit) {
        let mut items = Vec::with_capacity(tu.global_directives.len() + tu.global_declarations.len());
        for dir in &tu.global_directives {
            let minified = minify_wgsl_item(&dir.to_string());
            if !minified.is_empty() {
                items.push((String::new(), minified));
            }
        }
        for decl in &tu.global_declarations {
            if matches!(decl.node(), GlobalDeclaration::Void) {
                continue;
            }
            let ident_key = match decl.node() {
                GlobalDeclaration::TypeAlias(t) => t.ident.to_string(),
                GlobalDeclaration::Struct(s) => s.ident.to_string(),
                GlobalDeclaration::Declaration(d) => d.ident.to_string(),
                GlobalDeclaration::Function(f) => f.ident.to_string(),
                _ => String::new(),
            };
            let minified = minify_wgsl_item(&decl.to_string());
            if !minified.is_empty() {
                items.push((ident_key, minified));
            }
        }
        self.shaders.insert(artifact.to_owned(), items);
    }

    fn write_bundle(&self, dir: &PathBuf) {
        // Deduplicate all unique minified items and sort by (ident_key, text)
        // for deterministic ordering and maximum deflate window locality.
        let mut unique: BTreeMap<String, String> = BTreeMap::new();
        for items in self.shaders.values() {
            for (key, text) in items {
                unique
                    .entry(text.clone())
                    .and_modify(|existing| {
                        if key < existing {
                            *existing = key.clone();
                        }
                    })
                    .or_insert_with(|| key.clone());
            }
        }
        let mut sorted_items: Vec<(String, String)> =
            unique.into_iter().map(|(text, key)| (key, text)).collect();
        sorted_items.sort();
        let item_ids: BTreeMap<&str, u16> = sorted_items
            .iter()
            .enumerate()
            .map(|(i, (_, text))| {
                let id = u16::try_from(i).expect("unique WGSL decl count fits u16");
                (text.as_str(), id)
            })
            .collect();

        // Binary payload (uncompressed):
        //   u32 decl_count
        //   for each decl: u32 byte_len
        //   concatenated UTF-8 decl bytes (no separator needed; lengths are exact)
        //   u32 shader_count
        //   for each shader (in sorted artifact order):
        //     u16 item_count
        //     [u16; item_count] item_ids
        let mut raw = Vec::new();
        raw.extend_from_slice(&(sorted_items.len() as u32).to_le_bytes());
        for (_, text) in &sorted_items {
            raw.extend_from_slice(&(text.len() as u32).to_le_bytes());
        }
        for (_, text) in &sorted_items {
            raw.extend_from_slice(text.as_bytes());
        }
        raw.extend_from_slice(&(self.shaders.len() as u32).to_le_bytes());
        for items in self.shaders.values() {
            let count = u16::try_from(items.len()).expect("shader item count fits u16");
            raw.extend_from_slice(&count.to_le_bytes());
            for (_, text) in items {
                let id = item_ids[text.as_str()];
                raw.extend_from_slice(&id.to_le_bytes());
            }
        }

        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&raw).unwrap();
        let compressed = encoder.finish().unwrap();
        fs::write(dir.join("shader_pack.bin"), &compressed).unwrap();

        let mut rs = String::new();
        writeln!(rs, "pub(crate) const SHADER_COUNT: usize = {};", self.shaders.len()).unwrap();
        writeln!(rs, "pub(crate) const SHADER_PACK_UNCOMPRESSED_LEN: usize = {};", raw.len()).unwrap();
        writeln!(rs, "#[cfg(test)] pub(crate) const SHADER_NAMES: [&str; SHADER_COUNT] = [").unwrap();
        for name in self.shaders.keys() {
            writeln!(rs, "    \"{name}.wgsl\",").unwrap();
        }
        writeln!(rs, "];").unwrap();
        for (idx, name) in self.shaders.keys().enumerate() {
            let const_name = name.to_ascii_uppercase();
            writeln!(rs, "#[allow(dead_code)] pub(crate) const ID_{const_name}: usize = {idx};").unwrap();
        }
        fs::write(dir.join("shader_pack.rs"), rs).unwrap();
    }
}

struct ShaderCompiler<'a> {
    inner: wesl::Wesl<wesl::StandardResolver>,
    dir: PathBuf,
    packer: &'a mut ShaderPacker,
    source_order: &'a SourceOrderIndex,
}

impl<'a> ShaderCompiler<'a> {
    fn new(strip: bool, packer: &'a mut ShaderPacker, source_order: &'a SourceOrderIndex) -> Self {
        let mut inner = wesl::Wesl::new("shaders");
        inner.set_mangler(wesl::ManglerKind::None);
        if !strip {
            inner.set_options(wesl::CompileOptions {
                strip: false,
                ..Default::default()
            });
        }
        Self {
            inner,
            dir: out_dir(),
            packer,
            source_order,
        }
    }

    fn set_feature(&mut self, name: &str, enabled: bool) {
        self.inner.set_feature(name, enabled);
    }

    fn compile_module(&self, root: &str) -> wesl::CompileResult {
        let mut compiled = self
            .inner
            .compile(&root.parse().unwrap())
            .unwrap_or_else(|e| panic!("{root}: {e}"));
        canonicalize_translation_unit(&mut compiled.syntax, root, self.source_order);
        compiled
    }

    fn write_wgsl(&mut self, artifact: &str, compiled: &wesl::CompileResult) {
        fs::write(self.dir.join(format!("{artifact}.wgsl")), compiled.to_string()).unwrap();
        self.packer.record(artifact, &compiled.syntax);
    }

    // Method name and 2-argument signature are scanned by wgsl_audit.rs and
    // scripts/check-webgpu-wgsl.mjs to verify artifact inventory parity.
    fn build_artifact(&mut self, root: &str, artifact: &str) {
        let compiled = self.compile_module(root);
        self.write_wgsl(artifact, &compiled);
    }
}

fn main() {
    println!("cargo:rerun-if-changed=shaders");
    let source_order = SourceOrderIndex::scan(Path::new("shaders"));
    let mut packer = ShaderPacker::new();
    {
        let mut compiler = ShaderCompiler::new(false, &mut packer, &source_order);
        for (multisampled, artifact) in [(false, "lens_1x"), (true, "lens_4x")] {
            compiler.set_feature("msaa_depth", multisampled);
            compiler.build_artifact("package::lens", artifact);
        }
        compiler.build_artifact("package::decal_material_resolve", "decal_material_resolve");
        for (msaa, sss, fur) in [(false, "sss_1x", "fur_1x"), (true, "sss_4x", "fur_4x")] {
            compiler.set_feature("scatter_msaa", msaa);
            compiler.build_artifact("package::sss", sss);
            compiler.build_artifact("package::fur", fur);
        }
        compiler.build_artifact("package::ssao", "ssao");
        compiler.build_artifact("package::postprocess", "postprocess");
        compiler.build_artifact("package::refraction_depth", "refraction_depth");

        compiler.build_artifact("package::oit", "oit");
        compiler.build_artifact("package::vfx", "vfx");
        compiler.build_artifact("package::vfx_decal_1x", "vfx_decal_1x");
        compiler.build_artifact("package::vfx_decal_4x", "vfx_decal_4x");
    }
    material_shaders(&mut packer, &source_order);
    packer.write_bundle(&out_dir());
}

// The same WESL feature set determines the buffer ABI and texture declarations.
// A package-specific accessory gets its own binding, never a different meaning
// for an existing binding number.
fn material_shaders(packer: &mut ShaderPacker, source_order: &SourceOrderIndex) {
    let dir = out_dir();
    let mut compiler = ShaderCompiler::new(true, packer, source_order);
    let profiles = [
        (
            "CharacterPbr",
            "CharacterPbr(PbrMap::Multi)",
            "pbr multi table tile emission specular has_mask",
        ),
        (
            "Toon",
            "CharacterPbr(PbrMap::Toon)",
            "pbr toon table tile emission specular has_mask",
        ),
        (
            "Scroll",
            "CharacterPbr(PbrMap::Scroll)",
            "pbr scroll table tile emission specular has_mask",
        ),
        (
            "Tattoo",
            "CharacterPbr(PbrMap::Tattoo)",
            "pbr tattoo table tile emission specular has_mask",
        ),
        (
            "Aura",
            "CharacterPbr(PbrMap::Aura)",
            "pbr auxiliary table tile emission specular has_mask",
        ),
        (
            "Stockings",
            "CharacterStockings",
            "stockings table tile has_mask",
        ),
        (
            "Organic",
            "CharacterOrganic(OrganicMap::Paint)",
            "organic paint tile emission has_mask",
        ),
        (
            "Iris",
            "CharacterOrganic(OrganicMap::Iris)",
            "organic iris tile emission has_mask",
        ),
        (
            "SkinAura",
            "CharacterOrganic(OrganicMap::Aura)",
            "organic auxiliary tile emission has_mask",
        ),
        (
            "Bg",
            "EnvironmentBg(BgMap::Secondary)",
            "bg specular emission",
        ),
        (
            "Housing",
            "EnvironmentBg(BgMap::Crest)",
            "bg housing specular emission",
        ),
        (
            "Reflection",
            "CharacterPbr(PbrMap::Reflection)",
            "pbr reflection multi table tile emission specular has_mask",
        ),
        ("Water", "OpticalWater", "water"),
        (
            "Glass",
            "OpticalGlass",
            "glass table tile emission has_mask",
        ),
        (
            "Crystal",
            "OpticalCrystal",
            "crystal specular emission has_mask",
        ),
        ("LightShaft", "SpecialLightShaft", "shaft"),
        ("VerticalFog", "VerticalFog", "fog has_mask"),
    ];
    let mut layouts = String::from("impl MaterialLayoutKind { pub(crate) const ALL:&[Self]=&[");
    for (_, layout, _) in profiles {
        write!(layouts, "Self::{layout},").unwrap();
    }
    layouts.push_str("]; }");
    let mut uniforms = String::new();
    let mut pack = String::from(
        "impl MaterialValues { fn pack(&self, profile: MaterialLayoutKind) -> Vec<u8> { match profile {",
    );
    let mut inventory = String::new();
    let mut modules = layouts
        + ("impl MaterialLayoutKind { pub(crate) fn source(self, debug:bool) -> &'static str {match (self,debug) {");
    for (name, layout, features) in profiles {
        let fog = name == "VerticalFog";
        for feature in profiles.iter().flat_map(|(_, _, f)| f.split_whitespace()) {
            compiler.set_feature(feature, features.split_whitespace().any(|f| f == feature));
        }
        for debug in [false,true] {
            if fog && debug {
                continue;
            }
            compiler.set_feature("full", name != "LightShaft" || debug);
            compiler.set_feature("debug_view", debug);
            let root = if fog {
                "package::vertical_fog"
            } else {
                "package::main"
            };
            let mut shader = compiler.compile_module(root);
            let material = shader
                .syntax
                .global_declarations
                .iter_mut()
                .find_map(|node| match &mut **node {
                    GlobalDeclaration::Struct(st) if st.ident.to_string() == "Material" => Some(st),
                    _ => None,
                })
                .unwrap();
            let ty = format!("{name}Uniform");
            material.ident.rename(ty.clone());
            if !debug {
                writeln!(uniforms,"#[repr(C)] #[derive(Copy,Clone,bytemuck::Pod,bytemuck::Zeroable)] struct {ty} {{").unwrap();
                writeln!(
                    pack,
                    "MaterialLayoutKind::{layout}=>bytemuck::bytes_of(&{ty} {{"
                )
                .unwrap();
                for member in &material.members {
                    let field = &member.ident;
                    let rust = match member.ty.to_string().as_str() {
                        "vec4<f32>" => "[f32;4]",
                        "vec4<u32>" => "[u32;4]",
                        "array<vec4<f32>, 3>" => "[[f32;4];3]",
                        "array<vec4<f32>, 96>" => "[[f32;4];96]",
                        other => panic!("unsupported material field {field}: {other}"),
                    };
                    writeln!(uniforms, "{field}:{rust},").unwrap();
                    writeln!(pack, "{field}:self.{field},").unwrap();
                }
                uniforms.push_str("}\n");
                pack.push_str("}).to_vec(),\n");
            }
            // Re-canonicalize after renaming `Material` -> `{name}Uniform` so
            // struct ordering reflects the final emitted identifier.
            canonicalize_translation_unit(&mut shader.syntax, root, source_order);
            let file = if fog {
                "vertical_fog".to_owned()
            } else {
                format!(
                    "model_{}{}",
                    name.to_lowercase(),
                    if debug { "_debug" } else { "" },
                )
            };
            compiler.write_wgsl(&file, &shader);
            if !fog {
                let const_name = file.to_ascii_uppercase();
                writeln!(modules,"(Self::{layout},{debug})=>crate::render::model::shaders::get(crate::render::model::shaders::ID_{const_name}),").unwrap();
                writeln!(inventory, "{file}.wgsl").unwrap();
            }
        }
    }
    fs::write(
        dir.join("uniforms.rs"),
        format!("{uniforms}{pack} }} }} }}"),
    )
    .unwrap();
    modules.push_str("(Self::VerticalFog,_)=>crate::render::model::shaders::vertical_fog(), } } }");
    fs::write(dir.join("modules.rs"), modules).unwrap();
    let entries = inventory
        .lines()
        .map(|name| format!(r#"("{name}",include_str!(concat!(env!("OUT_DIR"),"/{name}"))),"#))
        .collect::<String>();
    fs::write(dir.join("material_inventory.rs"), format!("&[{entries}]")).unwrap();
    // Cargo reuses OUT_DIR across profile changes. Retire generated modules
    // that no longer belong to the inventory before browser validation.
    for entry in fs::read_dir(&dir).unwrap() {
        let path=entry.unwrap().path();
        let name=path.file_name().unwrap().to_string_lossy();
        if name.starts_with("model_") && name.ends_with(".wgsl") && !inventory.lines().any(|n|n==name) {
            fs::remove_file(path).unwrap();
        }
    }
    fs::write(dir.join("materials.txt"), inventory).unwrap();
    compiler.set_feature("emission", true);
    compiler.set_feature("fog", false);
    compiler.build_artifact("package::sky", "sky");
}
