//! Pure-CPU FFXIV AVFX parsing, curve/binder evaluation, and particle simulation.
pub mod parser;
pub mod sim;
pub(crate) mod tex;

pub use parser::*;
pub use sim::*;

#[cfg(test)]
mod retail_tests;
