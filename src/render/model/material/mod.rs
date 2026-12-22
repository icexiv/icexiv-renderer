//! Material data pipeline: bind groups + GPU texture upload, uniform
//! value builders, texture creation helpers, and uniform layouts.

mod bind_groups;
mod index_map;
mod layout;
pub(crate) use layout::*;
mod params;
mod textures;
mod texture_cache;
mod uniforms;

use super::*;

pub(crate) use bind_groups::*;
pub(crate) use params::*;
pub(crate) use textures::*;
pub(crate) use texture_cache::*;
pub(crate) use uniforms::*;
