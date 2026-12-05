//! Reads for siblings whose logical paths become known at the same dependency level.
use crate::assets::resource::{
    AssetRequest, AssetResponse, AsyncResource, Platform, ResourceError, Result,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::Arc,
};

enum CachedEntry {
    Found(Arc<[u8]>),
    NotFound,
    Error(Option<ResourceError>),
}

pub(super) struct ReadLayer<'a, R: ?Sized> {
    source: &'a R,
    files: RefCell<HashMap<String, CachedEntry>>,
}

impl<'a, R: AsyncResource + ?Sized> ReadLayer<'a, R> {
    pub(super) async fn fetch(source: &'a R, paths: impl IntoIterator<Item = String>) -> Self {
        let mut seen = HashSet::new();
        let requests: Vec<_> = paths
            .into_iter()
            .filter(|path| seen.insert(path.clone()))
            .map(AssetRequest::optional)
            .collect();
        let mut files = HashMap::with_capacity(requests.len());
        if !requests.is_empty() {
            let mut responses = source.read_batch(&requests).await.into_iter();
            for request in requests {
                let entry = match next_response(&mut responses, &request) {
                    Ok(AssetResponse::Found(bytes)) => CachedEntry::Found(Arc::from(bytes)),
                    Ok(AssetResponse::NotFound) => CachedEntry::NotFound,
                    Err(err) => CachedEntry::Error(Some(err)),
                };
                files.insert(request.path, entry);
            }
        }
        Self {
            source,
            files: RefCell::new(files),
        }
    }

    fn lookup(&self, request: &AssetRequest) -> Option<Result<AssetResponse>> {
        let mut files = self.files.borrow_mut();
        match files.get_mut(&request.path)? {
            CachedEntry::Found(bytes) => Some(Ok(AssetResponse::Found(bytes.to_vec()))),
            CachedEntry::NotFound => Some(if request.optional {
                Ok(AssetResponse::NotFound)
            } else {
                Err(ResourceError::FileNotFound {
                    path: request.path.clone(),
                })
            }),
            CachedEntry::Error(err) => err.take().map(Err),
        }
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
        match self.lookup(&AssetRequest::required(path)) {
            Some(Ok(AssetResponse::Found(bytes))) => Ok(bytes),
            Some(Ok(AssetResponse::NotFound)) => Err(ResourceError::FileNotFound {
                path: path.to_owned(),
            }),
            Some(Err(error)) => Err(error),
            None => self.source.read(path).await,
        }
    }

    async fn read_batch(&self, requests: &[AssetRequest]) -> Vec<Result<AssetResponse>> {
        let known: Vec<_> = requests.iter().map(|request| self.lookup(request)).collect();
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
        match self.files.borrow().get(path) {
            Some(CachedEntry::Found(_)) => Ok(true),
            Some(CachedEntry::NotFound) => Ok(false),
            _ => self.source.exists(path).await,
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingResource {
        files: HashMap<String, Vec<u8>>,
        reads: AtomicUsize,
        batches: AtomicUsize,
        exists_calls: AtomicUsize,
    }

    impl AsyncResource for CountingResource {
        async fn read(&self, path: &str) -> Result<Vec<u8>> {
            self.reads.fetch_add(1, Ordering::Relaxed);
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| ResourceError::FileNotFound {
                    path: path.to_owned(),
                })
        }

        async fn read_batch(&self, requests: &[AssetRequest]) -> Vec<Result<AssetResponse>> {
            self.batches.fetch_add(1, Ordering::Relaxed);
            requests
                .iter()
                .map(|req| match self.files.get(&req.path) {
                    Some(bytes) => Ok(AssetResponse::Found(bytes.clone())),
                    None if req.optional => Ok(AssetResponse::NotFound),
                    None => Err(ResourceError::FileNotFound {
                        path: req.path.clone(),
                    }),
                })
                .collect()
        }

        async fn exists(&self, path: &str) -> Result<bool> {
            self.exists_calls.fetch_add(1, Ordering::Relaxed);
            Ok(self.files.contains_key(path))
        }
    }

    #[test]
    fn read_layer_retains_found_and_absent_entries_across_sibling_reads() {
        let source = CountingResource {
            files: HashMap::from([("a.tex".into(), vec![1, 2, 3])]),
            reads: AtomicUsize::new(0),
            batches: AtomicUsize::new(0),
            exists_calls: AtomicUsize::new(0),
        };
        futures_executor::block_on(async {
            let layer = ReadLayer::fetch(
                &source,
                ["a.tex".into(), "missing.tex".into(), "a.tex".into()],
            )
            .await;
            assert_eq!(source.batches.load(Ordering::Relaxed), 1);

            // Repeated reads of both present and absent entries stay inside the layer.
            assert_eq!(layer.read("a.tex").await.unwrap(), vec![1, 2, 3]);
            assert_eq!(layer.read("a.tex").await.unwrap(), vec![1, 2, 3]);
            assert!(layer.read("missing.tex").await.unwrap_err().is_not_found());
            assert!(layer.read("missing.tex").await.unwrap_err().is_not_found());
            assert!(layer.exists("a.tex").await.unwrap());
            assert!(!layer.exists("missing.tex").await.unwrap());

            assert_eq!(source.reads.load(Ordering::Relaxed), 0);
            assert_eq!(source.exists_calls.load(Ordering::Relaxed), 0);
        });
    }
}
