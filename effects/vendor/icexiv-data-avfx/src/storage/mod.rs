//! Storage backends and SqPack routing. This layer returns logical file bytes
//! and deliberately knows nothing about MDL, Havok, AVFX, or other formats.

#[cfg(feature = "game-data")]
pub mod resource;
#[cfg(feature = "game-data")]
pub mod sqpack;
