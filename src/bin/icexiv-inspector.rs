#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    use clap::Parser;
    use icexiv_renderer::inspector::{self, Options};

    inspector::run(Options::parse())
}

#[cfg(target_arch = "wasm32")]
fn main() -> Result<(), &'static str> {
    Err("The SqPack inspector requires a native desktop.")
}
