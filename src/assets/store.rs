//! CPU-side, content-addressed asset storage.
//!
//! `Assets` is deliberately independent of `wgpu` and of the renderer. A
//! [`Scene`](crate::scene::Scene) stores [`AssetId`] values; the renderer is the
//! first component that turns those IDs into GPU handles.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::assets::{ModelAnimationSet, ModelSkeleton, WeaponModelData};

/// Stable identity for immutable CPU asset content.
///
/// IDs are content hashes rather than renderer-assigned handles, so two scenes
/// that load the same model can share the renderer's GPU cache entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AssetId(pub [u8; 32]);

impl AssetId {
    pub fn from_content(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    pub fn from_key(key: &str) -> Self {
        Self::from_content(key.as_bytes())
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::LowerHex for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:x}")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("missing {kind} asset {id}")]
    Missing { id: AssetId, kind: &'static str },
}

/// Typed CPU asset tables. GPU resources live exclusively in the renderer.
#[derive(Debug, Default)]
pub struct Assets {
    models: HashMap<AssetId, WeaponModelData>,
    skeletons: HashMap<AssetId, ModelSkeleton>,
    animations: HashMap<AssetId, ModelAnimationSet>,
}

impl Assets {
    pub fn insert_model(&mut self, model: WeaponModelData) -> AssetId {
        // Hash visual content, not diagnostics or display metadata, so the
        // same asset loaded through another probe can still share GPU data.
        let visual = (model.to_model_data(), model.model_main, model.stain_ids);
        let bytes = serde_json::to_vec(&visual).expect("model visual content is serializable");
        let id = AssetId::from_content(&bytes);
        self.models.insert(id, model);
        id
    }

    pub fn insert_model_with_id(&mut self, id: AssetId, model: WeaponModelData) -> AssetId {
        self.models.insert(id, model);
        id
    }

    pub fn insert_skeleton(&mut self, id: AssetId, skeleton: ModelSkeleton) -> AssetId {
        self.skeletons.insert(id, skeleton);
        id
    }

    pub fn insert_animations(&mut self, id: AssetId, animations: ModelAnimationSet) -> AssetId {
        self.animations.insert(id, animations);
        id
    }

    pub fn model(&self, id: AssetId) -> Result<&WeaponModelData, AssetError> {
        self.models
            .get(&id)
            .ok_or(AssetError::Missing { id, kind: "model" })
    }

    pub fn skeleton(&self, id: AssetId) -> Result<&ModelSkeleton, AssetError> {
        self.skeletons.get(&id).ok_or(AssetError::Missing {
            id,
            kind: "skeleton",
        })
    }

    pub fn animations(&self, id: AssetId) -> Result<&ModelAnimationSet, AssetError> {
        self.animations.get(&id).ok_or(AssetError::Missing {
            id,
            kind: "animation",
        })
    }

    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    pub fn skeleton_count(&self) -> usize {
        self.skeletons.len()
    }

    pub fn animation_count(&self) -> usize {
        self.animations.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> WeaponModelData {
        crate::scene::empty_model_data()
    }

    #[test]
    fn identical_model_content_gets_the_same_id() {
        let mut assets = Assets::default();
        let a = assets.insert_model(model());
        let b = assets.insert_model(model());
        assert_eq!(a, b);
        assert_eq!(assets.model_count(), 1);
    }

    #[test]
    fn display_metadata_does_not_break_visual_reuse() {
        let mut assets = Assets::default();
        let mut first = model();
        first.item_name = "first".into();
        let a = assets.insert_model(first);
        let mut second = model();
        second.item_name = "second".into();
        let b = assets.insert_model(second);
        assert_eq!(a, b);
    }

    #[test]
    fn missing_assets_are_typed_errors() {
        let assets = Assets::default();
        let id = AssetId::from_key("missing");
        assert!(matches!(
            assets.model(id),
            Err(AssetError::Missing { kind: "model", .. })
        ));
    }
}
