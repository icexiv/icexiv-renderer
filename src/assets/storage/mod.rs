//! Storage backends and SqPack routing. This layer returns logical file bytes
//! and deliberately knows nothing about MDL, Havok, AVFX, or other formats.

pub mod resource;
pub mod sqpack;
