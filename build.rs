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
    compiler.set_feature("hardware_dissolve", false);
    compiler.build_artifact(&"package::main".parse().unwrap(), "model");
    compiler.set_feature("hardware_dissolve", true);
    compiler.build_artifact(&"package::main".parse().unwrap(), "model_hardware_dissolve");
    compiler.build_artifact(&"package::decal_material_resolve".parse().unwrap(), "decal_material_resolve");
    compiler.build_artifact(&"package::sss".parse().unwrap(), "sss");
    compiler.build_artifact(&"package::ssao".parse().unwrap(), "ssao");
    compiler.build_artifact(&"package::postprocess".parse().unwrap(), "postprocess");
    compiler.build_artifact(&"package::refraction_depth".parse().unwrap(), "refraction_depth");
    compiler.build_artifact(&"package::vertical_fog".parse().unwrap(), "vertical_fog");
    compiler.build_artifact(&"package::oit".parse().unwrap(), "oit");
    compiler.build_artifact(&"package::vfx".parse().unwrap(), "vfx");
    compiler.build_artifact(&"package::vfx_decal_1x".parse().unwrap(), "vfx_decal_1x");
    compiler.build_artifact(&"package::vfx_decal_4x".parse().unwrap(), "vfx_decal_4x");
}
