//! CPU-side, content-addressed asset storage.
//!
//! `Assets` is deliberately independent of `wgpu` and of the renderer. A
//! [`Scene`](crate::scene::Scene) stores [`AssetId`] values; the renderer is the
//! first component that turns those IDs into GPU handles.

use std::collections::HashMap;
use std::fmt;
use std::io;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::assets::formats::havok::{animation::ModelAnimationSet, skeleton::ModelSkeleton};
use crate::assets::model::{LoadedModel, ModelAsset};
use crate::assets::storage::resource::ResourceError;
use crate::diagnostics::DiagnosticEvent;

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

/// Typed CPU asset table and loader error.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("missing {kind} asset {id}")]
    Missing { id: AssetId, kind: &'static str },
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("failed to load {kind} asset: {reason}")]
    Load { kind: &'static str, reason: String },
    #[error("unsupported asset specification: {reason}")]
    Unsupported { reason: String },
}

struct Sha256Writer(Sha256);

impl io::Write for Sha256Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Compute a deterministic SHA-256 content hash for a [`ModelAsset`] without
/// allocating JSON buffers for raw texture payloads.
pub fn model_asset_content_id(model: &ModelAsset) -> AssetId {
    let mut writer = Sha256Writer(Sha256::new());
    let _ = serde_json::to_writer(&mut writer, &model.bounds);
    let _ = serde_json::to_writer(&mut writer, &model.materials);
    let _ = serde_json::to_writer(&mut writer, &model.meshes);
    let _ = serde_json::to_writer(&mut writer, &model.mesh_components);

    writer.0.update((model.textures.len() as u64).to_le_bytes());
    for texture in &model.textures {
        writer.0.update((texture.path.len() as u64).to_le_bytes());
        writer.0.update(texture.path.as_bytes());
        let _ = serde_json::to_writer(&mut writer, &texture.kind);
        let _ = serde_json::to_writer(&mut writer, &texture.texel_layout);
        hash_texture_payload(&mut writer, texture);
    }

    AssetId(writer.0.finalize().into())
}

/// Identity of texture pixels and mip layout, independent of the assigning material or path.
pub(crate) fn texture_payload_id(texture: &crate::assets::ModelTexture) -> AssetId {
    let mut writer = Sha256Writer(Sha256::new());
    hash_texture_payload(&mut writer, texture);
    AssetId(writer.0.finalize().into())
}

fn hash_texture_payload(writer: &mut Sha256Writer, texture: &crate::assets::ModelTexture) {
    writer.0.update(texture.width.to_le_bytes());
    writer.0.update(texture.height.to_le_bytes());
    writer.0.update(texture.array_size.to_le_bytes());
    writer.0.update(texture.array_layer_height.to_le_bytes());
    writer.0.update((texture.rgba.len() as u64).to_le_bytes());
    writer.0.update(&texture.rgba);
    match &texture.rgba_f32 {
        Some(pixels) => {
            writer.0.update([1]);
            writer.0.update((pixels.len() as u64).to_le_bytes());
            writer.0.update(bytemuck::cast_slice(pixels));
        }
        None => writer.0.update([0]),
    }
    for mip in &texture.cube_mips {
        writer.0.update((mip.len() as u64).to_le_bytes());
        writer.0.update(mip);
    }
    match &texture.bc {
        Some(bc) => {
            writer.0.update([1]);
            let _ = serde_json::to_writer(&mut *writer, &bc.format);
            writer.0.update((bc.mips.len() as u64).to_le_bytes());
            for mip in &bc.mips {
                writer.0.update(mip.width.to_le_bytes());
                writer.0.update(mip.height.to_le_bytes());
                writer.0.update((mip.data.len() as u64).to_le_bytes());
                writer.0.update(&mip.data);
            }
        }
        None => writer.0.update([0]),
    }
}

/// Typed CPU asset tables. GPU resources live exclusively in the renderer.
#[derive(Debug, Default)]
pub struct Assets {
    models: HashMap<AssetId, ModelAsset>,
    skeletons: HashMap<AssetId, ModelSkeleton>,
    animations: HashMap<AssetId, ModelAnimationSet>,
}

impl Assets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a renderable model (`ModelAsset`, `LoadedModel`, or `ModelData`)
    /// keyed by its visual content hash.
    pub fn insert_model(&mut self, model: impl Into<ModelAsset>) -> AssetId {
        let asset = model.into();
        let id = model_asset_content_id(&asset);
        self.models.insert(id, asset);
        id
    }

    /// Insert a [`LoadedModel`] and return both its visual [`AssetId`] and its
    /// structured [`DiagnosticEvent`]s.
    pub fn insert_loaded_model(&mut self, model: LoadedModel) -> (AssetId, Vec<DiagnosticEvent>) {
        let diagnostics = model.diagnostic_events();
        let id = self.insert_model(model);
        (id, diagnostics)
    }

    pub fn insert_model_with_id(&mut self, id: AssetId, model: impl Into<ModelAsset>) -> AssetId {
        self.models.insert(id, model.into());
        id
    }

    /// Intern a decoded rig, including its per-character body scaling.
    pub fn intern_skeleton(&mut self, skeleton: ModelSkeleton) -> AssetId {
        let mut hash = Sha256::new();
        hash.update((skeleton.bone_names.len() as u64).to_le_bytes());
        for name in &skeleton.bone_names {
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
        }
        hash.update((skeleton.parent_indices.len() as u64).to_le_bytes());
        for parent in &skeleton.parent_indices {
            hash.update(parent.to_le_bytes());
        }
        hash.update((skeleton.rest_pose.len() as u64).to_le_bytes());
        for bone in &skeleton.rest_pose {
            for value in bone.translation.into_iter().chain(bone.rotation).chain(bone.scale) {
                hash.update(value.to_le_bytes());
            }
        }
        if let Some(scaling) = skeleton.body_scaling {
            for value in [scaling.height, scaling.tail].into_iter().chain(scaling.bust) {
                hash.update(value.to_le_bytes());
            }
        }
        let id = AssetId(hash.finalize().into());
        self.skeletons.entry(id).or_insert(skeleton);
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

    pub fn model(&self, id: AssetId) -> Result<&ModelAsset, AssetError> {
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

    pub fn contains_model(&self, id: AssetId) -> bool {
        self.models.contains_key(&id)
    }

    pub fn contains_skeleton(&self, id: AssetId) -> bool {
        self.skeletons.contains_key(&id)
    }

    pub fn contains_animations(&self, id: AssetId) -> bool {
        self.animations.contains_key(&id)
    }

    pub fn remove_model(&mut self, id: AssetId) -> Option<ModelAsset> {
        self.models.remove(&id)
    }

    pub fn remove_skeleton(&mut self, id: AssetId) -> Option<ModelSkeleton> {
        self.skeletons.remove(&id)
    }

    pub fn remove_animations(&mut self, id: AssetId) -> Option<ModelAnimationSet> {
        self.animations.remove(&id)
    }

    pub fn clear(&mut self) {
        self.models.clear();
        self.skeletons.clear();
        self.animations.clear();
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

    fn loaded_model() -> LoadedModel {
        crate::scene::empty_model_data()
    }

    #[test]
    fn identical_model_content_gets_the_same_id() {
        let mut assets = Assets::default();
        let a = assets.insert_model(loaded_model());
        let b = assets.insert_model(loaded_model());
        assert_eq!(a, b);
        assert_eq!(assets.model_count(), 1);
    }

    #[test]
    fn display_metadata_does_not_break_visual_reuse() {
        let mut assets = Assets::default();
        let mut first = loaded_model();
        first.item_name = "first".into();
        let a = assets.insert_model(first);
        let mut second = loaded_model();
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
