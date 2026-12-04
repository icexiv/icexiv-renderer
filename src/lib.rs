//! Unified FFXIV native and WebGPU model, character, animation, and AVFX renderer.
pub mod animation;
pub mod assets;
pub mod legacy;
pub mod paths;
pub mod prelude;
pub mod render;
pub mod scene;

pub use animation::{AnimationError, PapPose};
pub use assets::resource;
pub use paths::material_paths;
pub use scene::*;
pub use wgpu;

#[cfg(all(feature = "inspector", not(target_arch = "wasm32")))]
pub mod inspector;
