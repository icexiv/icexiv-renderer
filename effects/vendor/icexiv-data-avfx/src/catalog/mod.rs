//! Structured game-data catalogs (collection, crafting, furniture) and export.

pub mod classification;
pub mod collection;
pub mod craft;
#[cfg(feature = "game-data")]
pub mod export;
pub mod furniture;
#[cfg(feature = "game-data")]
pub mod game_data;
