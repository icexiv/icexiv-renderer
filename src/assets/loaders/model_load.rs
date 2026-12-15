use super::staining::normalize_stain_ids;
use crate::assets::model::{
    ModelCatalogItem, ModelLoadCandidateDiagnostic, ModelLoadCandidateStatus, ModelLoadDiagnostic,
    ModelLoadRole, PackedModelId,
};

#[cfg(not(target_arch = "wasm32"))]
pub fn normalize_game_dir(path: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    if path.join("sqpack").is_dir() {
        return Ok(path.to_path_buf());
    }
    let nested = path.join("game");
    if nested.join("sqpack").is_dir() {
        return Ok(nested);
    }
    anyhow::bail!(
        "game directory does not contain sqpack/: {}",
        path.display()
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelLoadRequest {
    pub item_id: u32,
    pub item_name: String,
    pub model_main: u64,
    pub model_sub: u64,
    pub stain_ids: [u8; 2],
}

impl ModelLoadRequest {
    pub fn primary_model(&self) -> PackedModelId {
        PackedModelId::from_raw(self.model_main)
    }

    pub fn secondary_model(&self) -> Option<PackedModelId> {
        (self.model_sub != 0).then(|| PackedModelId::from_raw(self.model_sub))
    }

    pub fn with_stain_ids(mut self, stain_ids: [u8; 2]) -> Self {
        self.stain_ids = stain_ids;
        self
    }

    pub(super) fn normalized_stain_ids(&self) -> [u8; 2] {
        normalize_stain_ids(self.stain_ids)
    }
}

impl From<&ModelCatalogItem> for ModelLoadRequest {
    fn from(item: &ModelCatalogItem) -> Self {
        Self {
            item_id: item.id,
            item_name: item.name.clone(),
            model_main: item.model_main,
            model_sub: item.model_sub,
            stain_ids: [0, 0],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ModelMeshLoadFailure {
    pub(super) model: PackedModelId,
    pub(super) candidates: Vec<ModelLoadCandidateDiagnostic>,
}

impl ModelMeshLoadFailure {
    pub(super) fn new(model: PackedModelId, candidates: Vec<ModelLoadCandidateDiagnostic>) -> Self {
        Self { model, candidates }
    }

    pub(super) fn message(&self) -> String {
        let tried = self
            .candidates
            .iter()
            .map(|candidate| format!("{}: {}", candidate.path, candidate.error))
            .collect::<Vec<_>>()
            .join("; ");
        format!(
            "unable to read model {} (tried: {})",
            self.model.model_id, tried
        )
    }

    pub(super) fn into_error(self) -> anyhow::Error {
        anyhow::anyhow!(self.message())
    }

    pub(super) fn into_diagnostic(self, role: ModelLoadRole) -> ModelLoadDiagnostic {
        ModelLoadDiagnostic {
            role,
            model: self.model,
            error: self.message(),
            candidates: self.candidates,
        }
    }
}

pub(super) fn model_load_candidate(
    path: String,
    status: ModelLoadCandidateStatus,
    error: impl Into<String>,
) -> ModelLoadCandidateDiagnostic {
    ModelLoadCandidateDiagnostic {
        path,
        status,
        error: error.into(),
    }
}

pub(super) fn resource_error_status(
    error: &crate::assets::resource::ResourceError,
) -> ModelLoadCandidateStatus {
    match error {
        crate::assets::resource::ResourceError::FileNotFound { .. } => {
            ModelLoadCandidateStatus::Missing
        }
        _ => ModelLoadCandidateStatus::ReadError,
    }
}
