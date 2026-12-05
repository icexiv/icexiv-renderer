//! Reads for siblings whose logical paths become known at the same dependency level.
use crate::assets::resource::{
    AssetRequest, AssetResponse, AsyncResource, Platform, ResourceError, Result,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

pub(super) struct ReadLayer<'a, R: ?Sized> {
    source: &'a R,
    files: RefCell<HashMap<String, Result<AssetResponse>>>,
}

impl<'a, R: AsyncResource + ?Sized> ReadLayer<'a, R> {
    pub(super) async fn fetch(source: &'a R, paths: impl IntoIterator<Item = String>) -> Self {
        let mut seen = HashSet::new();
        let requests: Vec<_> = paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .map(AssetRequest::optional)
            .collect();
        let mut files = HashMap::new();
        if !requests.is_empty() {
            let mut responses = source.read_batch(&requests).await.into_iter();
            for request in requests {
                files.insert(
                    request.path.clone(),
                    next_response(&mut responses, &request),
                );
            }
        }
        Self {
            source,
            files: RefCell::new(files),
        }
    }

    fn take(&self, request: &AssetRequest) -> Option<Result<AssetResponse>> {
        self.files
            .borrow_mut()
            .remove(&request.path)
            .map(|result| match result {
                Ok(AssetResponse::NotFound) if !request.optional => {
                    Err(ResourceError::FileNotFound {
                        path: request.path.clone(),
                    })
                }
                other => other,
            })
    }
}

fn next_response(
    results: &mut impl Iterator<Item = Result<AssetResponse>>,
    request: &AssetRequest,
) -> Result<AssetResponse> {
    results.next().unwrap_or_else(|| {
        Err(ResourceError::Other(format!(
            "missing batch response for {}",
            request.path
        )))
    })
}

impl<R: AsyncResource + ?Sized> AsyncResource for ReadLayer<'_, R> {
    async fn read(&self, path: &str) -> Result<Vec<u8>> {
        match self.take(&AssetRequest::optional(path)) {
            Some(Ok(AssetResponse::Found(bytes))) => Ok(bytes),
            Some(Ok(AssetResponse::NotFound)) => Err(ResourceError::FileNotFound {
                path: path.to_owned(),
            }),
            Some(Err(error)) => Err(error),
            None => self.source.read(path).await,
        }
    }

    async fn read_batch(&self, requests: &[AssetRequest]) -> Vec<Result<AssetResponse>> {
        let known: Vec<_> = requests.iter().map(|request| self.take(request)).collect();
        let missing: Vec<_> = requests
            .iter()
            .zip(&known)
            .filter(|(_, found)| found.is_none())
            .map(|(request, _)| request.clone())
            .collect();
        let mut fetched = if missing.is_empty() {
            Vec::new()
        } else {
            self.source.read_batch(&missing).await
        }
        .into_iter();
        requests
            .iter()
            .zip(known)
            .map(|(request, found)| found.unwrap_or_else(|| next_response(&mut fetched, request)))
            .collect()
    }

    async fn exists(&self, path: &str) -> Result<bool> {
        self.source.exists(path).await
    }
    fn platform(&self) -> Platform {
        self.source.platform()
    }

    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(
        &self,
        layer: &str,
        requested: &str,
        selected: Option<&str>,
        candidate: Option<usize>,
    ) {
        self.source
            .assembly_choice(layer, requested, selected, candidate);
    }
}
