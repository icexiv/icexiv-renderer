//! Byte-to-structure codecs, grouped by source format.
//!
//! Codecs here consume complete logical file bytes (already extracted from
//! SqPack) and do not perform I/O. Storage and asset loading live elsewhere.

pub mod avfx;
#[cfg(feature = "game-data")]
pub mod eqp;
pub mod havok;
pub mod imc;
#[cfg(feature = "game-data")]
pub mod mdl;
#[cfg(feature = "game-data")]
pub mod stm;
#[cfg(feature = "game-data")]
pub(crate) mod tex;
