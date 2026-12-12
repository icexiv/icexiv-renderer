//! Unified FFXIV native and WebGPU model, character, animation, and AVFX renderer.
//!
//! New hosts should import from [`prelude`] or use the explicit [`assets`],
//! [`scene`], [`render`], and [`diagnostics`] modules.

pub mod animation;
pub mod assets;
pub mod audio;
mod color;
pub mod diagnostics;
pub mod paths;
pub mod prelude;
pub mod render;
pub mod scene;

pub use wgpu;

#[cfg(all(feature = "inspector", not(target_arch = "wasm32")))]
pub mod inspector;
