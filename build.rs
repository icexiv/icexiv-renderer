//! Build-time WESL shader compilation.
//!
//! Compiles `shaders/*.wesl` into plain WGSL artifacts in `OUT_DIR`.
fn main() {
    println!("cargo:rerun-if-changed=shaders");
    let mut compiler = wesl::Wesl::new("shaders");
    compiler
        .set_mangler(wesl::ManglerKind::None)
        .set_options(wesl::CompileOptions {
            strip: false,
            ..Default::default()
        });
    for (multisampled, artifact) in [(false, "lens_1x"), (true, "lens_4x")] {
        compiler.set_feature("msaa_depth", multisampled);
        compiler.build_artifact(&"package::lens".parse().unwrap(), artifact);
    }
    material_shaders();
    compiler.build_artifact(&"package::decal_material_resolve".parse().unwrap(), "decal_material_resolve");
    for (msaa, sss, fur) in [(false, "sss_1x", "fur_1x"), (true, "sss_4x", "fur_4x")] {
        compiler.set_feature("scatter_msaa", msaa);
        compiler.build_artifact(&"package::sss".parse().unwrap(), sss);
        compiler.build_artifact(&"package::fur".parse().unwrap(), fur);
    }
    compiler.build_artifact(&"package::ssao".parse().unwrap(), "ssao");
    compiler.build_artifact(&"package::postprocess".parse().unwrap(), "postprocess");
    compiler.build_artifact(&"package::refraction_depth".parse().unwrap(), "refraction_depth");

    compiler.build_artifact(&"package::oit".parse().unwrap(), "oit");
    compiler.build_artifact(&"package::vfx".parse().unwrap(), "vfx");
    compiler.build_artifact(&"package::vfx_decal_1x".parse().unwrap(), "vfx_decal_1x");
    compiler.build_artifact(&"package::vfx_decal_4x".parse().unwrap(), "vfx_decal_4x");
}

// The same WESL feature set determines the buffer ABI and texture declarations.
// A package-specific accessory gets its own binding, never a different meaning
// for an existing binding number.
fn material_shaders() {
    use std::fmt::Write;
    use std::fs;
    use wesl::syntax::GlobalDeclaration;
    let dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut compiler = wesl::Wesl::new("shaders");
    compiler.set_mangler(wesl::ManglerKind::None);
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
            let mut shader = compiler
                .compile(&root.parse().unwrap())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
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
            let file = if fog {
                "vertical_fog".to_owned()
            } else {
                format!(
                    "model_{}{}",
                    name.to_lowercase(),
                    if debug { "_debug" } else { "" },
                )
            };
            shader.write_artifact(&file);
            if !fog {
                writeln!(modules,"(Self::{layout},{debug})=>include_str!(concat!(env!(\"OUT_DIR\"),\"/{file}.wgsl\")),").unwrap();
                writeln!(inventory, "{file}.wgsl").unwrap();
            }
        }
    }
    fs::write(
        dir.join("uniforms.rs"),
        format!("{uniforms}{pack} }} }} }}"),
    )
    .unwrap();
    modules.push_str("(Self::VerticalFog,_)=>include_str!(concat!(env!(\"OUT_DIR\"),\"/vertical_fog.wgsl\")), } } }");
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
    compiler.build_artifact(&"package::sky".parse().unwrap(), "sky");
}
