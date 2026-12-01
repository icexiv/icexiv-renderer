//! Build-time WESL shader compilation.
//!
//! Compiles `shaders/*.wesl` into plain WGSL artifacts in `OUT_DIR`.
fn main() {
    let mut compiler = wesl::Wesl::new("shaders");
    compiler
        .set_mangler(wesl::ManglerKind::None)
        .set_options(wesl::CompileOptions {
            strip: false,
            ..Default::default()
        });
    compiler.build_artifact(&"package::main".parse().unwrap(), "model");
    compiler.build_artifact(&"package::postprocess".parse().unwrap(), "postprocess");
    compiler.build_artifact(&"package::vfx".parse().unwrap(), "vfx");
    compiler.build_artifact(&"package::vfx_decal_1x".parse().unwrap(), "vfx_decal_1x");
    compiler.build_artifact(&"package::vfx_decal_4x".parse().unwrap(), "vfx_decal_4x");
}
