//! Unified FFXIV native and WebGPU model, character, animation, and AVFX renderer.
//!
//! New hosts should import from [`prelude`] or use the explicit [`assets`],
//! [`scene`], [`render`], and [`diagnostics`] modules.
//!
//! Pre-`0.1.0-alpha.1` compatibility types (`EffectPlayer`, `WeaponModelData`, `WeaponRenderer`,
//! etc.) live under [`legacy`] when the default `legacy` feature is enabled.

pub mod animation;
pub mod assets;
pub mod diagnostics;
pub mod paths;
pub mod prelude;
pub mod render;
pub mod scene;

#[cfg(feature = "legacy")]
pub mod legacy;

pub use wgpu;

#[cfg(all(feature = "inspector", not(target_arch = "wasm32")))]
pub mod inspector;
