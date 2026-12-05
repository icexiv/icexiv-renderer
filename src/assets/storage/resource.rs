//! Backend-independent resource interfaces built on `icexiv-data`.
//!
//! Filesystem, browser handles and network clients belong to callers, not to the parsers.
//! [`AsyncResource`] is the primary interface; synchronous hosts can implement
//! [`Resource`] and adapt it via [`SyncResource`].

use std::{
    collections::HashMap,
    future::{Future, ready},
    io,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Platform {
    #[default]
    Win32,
    PS3,
    PS4,
}

/// Typed resource I/O error shared by synchronous and asynchronous resource backends.
#[derive(Debug, thiserror::Error)]
pub enum ResourceError {
    #[error("file not found: {path}")]
    FileNotFound { path: String },
    #[error("invalid resource path: {path}")]
    InvalidPath { path: String },
    #[error("resource read cancelled: {path}")]
    Cancelled { path: String },
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("{0}")]
    Other(String),
}

impl ResourceError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::FileNotFound { .. })
    }
}

pub type Result<T> = std::result::Result<T, ResourceError>;

/// Single logical file fetch request used by [`Resource::read_batch`] and
/// [`AsyncResource::read_batch`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AssetRequest {
    pub path: String,
    pub optional: bool,
}

impl AssetRequest {
    pub fn required(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            optional: false,
        }
    }

    pub fn optional(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            optional: true,
        }
    }
}

/// Single logical file fetch outcome returned from batched resource reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetResponse {
    Found(Vec<u8>),
    NotFound,
}

impl AssetResponse {
    pub fn into_bytes(self) -> Option<Vec<u8>> {
        match self {
            Self::Found(bytes) => Some(bytes),
            Self::NotFound => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Found(bytes) => Some(bytes.as_slice()),
            Self::NotFound => None,
        }
    }
}

/// Synchronous resource backend (native SqPack, in-memory tables, recording wrappers).
pub trait Resource {
    fn read(&mut self, path: &str) -> Result<Vec<u8>>;
    fn exists(&mut self, path: &str) -> bool;

    /// Returns `Ok(None)` for known absence, never swallowing I/O or integrity failures.
    fn read_optional(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        match self.read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(ResourceError::FileNotFound { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Read a batch of requests in order.
    fn read_batch(&mut self, requests: &[AssetRequest]) -> Vec<Result<AssetResponse>> {
        requests
            .iter()
            .map(|req| match self.read(&req.path) {
                Ok(bytes) => Ok(AssetResponse::Found(bytes)),
                Err(ResourceError::FileNotFound { .. }) if req.optional => {
                    Ok(AssetResponse::NotFound)
                }
                Err(err) => Err(err),
            })
            .collect()
    }

    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(
        &mut self,
        _layer: &str,
        _requested: &str,
        _selected: Option<&str>,
        _candidate: Option<usize>,
    ) {
    }

    fn platform(&self) -> Platform {
        Platform::Win32
    }

    /// Wrap this synchronous resource as an [`AsyncResource`] with zero runtime overhead.
    fn into_async(self) -> SyncResource<Self>
    where
        Self: Sized,
    {
        SyncResource::new(self)
    }
}

impl<R: Resource + ?Sized> Resource for &mut R {
    fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        (**self).read(path)
    }
    fn exists(&mut self, path: &str) -> bool {
        (**self).exists(path)
    }
    fn read_optional(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        (**self).read_optional(path)
    }
    fn read_batch(&mut self, requests: &[AssetRequest]) -> Vec<Result<AssetResponse>> {
        (**self).read_batch(requests)
    }
    fn platform(&self) -> Platform {
        (**self).platform()
    }
    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(
        &mut self,
        layer: &str,
        requested: &str,
        selected: Option<&str>,
        candidate: Option<usize>,
    ) {
        (**self).assembly_choice(layer, requested, selected, candidate);
    }
}

/// Poll a loader backed by a synchronous resource. All reads must complete immediately.
pub(crate) fn block_on_ready<F: Future>(future: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("synchronous resource returned a pending future"),
    }
}

/// Primary asynchronous resource backend shared by Native async hosts and Web VFS/Worker hosts.
///
/// Takes `&self` so callers and [`read_batch`](AsyncResource::read_batch) implementations
/// can issue concurrent fetches without exclusive borrow conflicts.
pub trait AsyncResource {
    fn read<'a>(&'a self, path: &'a str) -> impl Future<Output = Result<Vec<u8>>> + 'a;

    /// `Ok(None)` means known absence, never permission/I/O/decompression failure.
    fn read_optional<'a>(
        &'a self,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<Vec<u8>>>> + 'a {
        async move {
            match self.read(path).await {
                Ok(bytes) => Ok(Some(bytes)),
                Err(ResourceError::FileNotFound { .. }) => Ok(None),
                Err(err) => Err(err),
            }
        }
    }

    /// Fetch a batch of logical paths. Remote/Web hosts should override this to
    /// issue parallel requests in a single round-trip.
    fn read_batch<'a>(
        &'a self,
        requests: &'a [AssetRequest],
    ) -> impl Future<Output = Vec<Result<AssetResponse>>> + 'a {
        async move {
            let mut results = Vec::with_capacity(requests.len());
            for req in requests {
                let res = match self.read(&req.path).await {
                    Ok(bytes) => Ok(AssetResponse::Found(bytes)),
                    Err(ResourceError::FileNotFound { .. }) if req.optional => {
                        Ok(AssetResponse::NotFound)
                    }
                    Err(err) => Err(err),
                };
                results.push(res);
            }
            results
        }
    }

    fn exists<'a>(&'a self, path: &'a str) -> impl Future<Output = Result<bool>> + 'a {
        async move { self.read_optional(path).await.map(|bytes| bytes.is_some()) }
    }

    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(
        &self,
        _layer: &str,
        _requested: &str,
        _selected: Option<&str>,
        _candidate: Option<usize>,
    ) {
    }

    fn platform(&self) -> Platform {
        Platform::Win32
    }
}

/// Synchronous-to-asynchronous wrapper adapting any [`Resource`] to [`AsyncResource`]
/// without requiring an async executor.
pub struct SyncResource<R> {
    inner: Mutex<R>,
    platform: Platform,
}

impl<R: Resource> SyncResource<R> {
    pub fn new(resource: R) -> Self {
        let platform = resource.platform();
        Self {
            inner: Mutex::new(resource),
            platform,
        }
    }

    pub fn into_inner(self) -> R {
        self.inner.into_inner().unwrap_or_else(|e| e.into_inner())
    }
}

impl<R: Resource> AsyncResource for SyncResource<R> {
    fn read<'a>(&'a self, path: &'a str) -> impl Future<Output = Result<Vec<u8>>> + 'a {
        let result = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .read(path);
        ready(result)
    }

    fn read_batch<'a>(
        &'a self,
        requests: &'a [AssetRequest],
    ) -> impl Future<Output = Vec<Result<AssetResponse>>> + 'a {
        let result = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .read_batch(requests);
        ready(result)
    }

    fn read_optional<'a>(
        &'a self,
        path: &'a str,
    ) -> impl Future<Output = Result<Option<Vec<u8>>>> + 'a {
        ready(
            self.inner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .read_optional(path),
        )
    }

    fn exists<'a>(&'a self, path: &'a str) -> impl Future<Output = Result<bool>> + 'a {
        ready(Ok(self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .exists(path)))
    }

    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(
        &self,
        layer: &str,
        requested: &str,
        selected: Option<&str>,
        candidate: Option<usize>,
    ) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .assembly_choice(layer, requested, selected, candidate);
    }

    fn platform(&self) -> Platform {
        self.platform
    }
}

#[derive(Clone, Default)]
pub struct MemoryResource {
    files: Arc<HashMap<String, Vec<u8>>>,
}

impl MemoryResource {
    pub fn new(files: HashMap<String, Vec<u8>>) -> Self {
        Self {
            files: Arc::new(
                files
                    .into_iter()
                    .map(|(path, data)| (crate::assets::sqpack::normalize_game_path(&path), data))
                    .collect(),
            ),
        }
    }

    fn read_shared(&self, path: &str) -> Result<Vec<u8>> {
        self.files
            .get(&crate::assets::sqpack::normalize_game_path(path))
            .cloned()
            .ok_or_else(|| ResourceError::FileNotFound {
                path: path.to_owned(),
            })
    }
}

impl Resource for MemoryResource {
    fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        self.read_shared(path)
    }

    fn exists(&mut self, path: &str) -> bool {
        self.files
            .contains_key(&crate::assets::sqpack::normalize_game_path(path))
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native_sqpack {
    use super::{Resource, ResourceError, Result, block_on_ready};
    use icexiv_data::sqpack::{self, PackSource, ReadAt, SqPack};
    use std::collections::HashSet;
    use std::fs::{self, File};
    use std::future::{Future, ready};
    use std::io::{self, Read, Seek, SeekFrom};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    struct StdFsFile {
        file: Mutex<File>,
        len: u64,
    }

    impl ReadAt for StdFsFile {
        type Error = io::Error;

        fn len(&self) -> u64 {
            self.len
        }

        fn read_at(
            &self,
            offset: u64,
            length: usize,
        ) -> impl Future<Output = std::result::Result<Vec<u8>, Self::Error>> {
            let result = (|| {
                let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
                file.seek(SeekFrom::Start(offset))?;
                let mut buf = vec![0_u8; length];
                file.read_exact(&mut buf)?;
                Ok(buf)
            })();
            ready(result)
        }
    }

    struct StdFsPackSource {
        root: PathBuf,
        known_files: Option<HashSet<String>>,
    }

    impl StdFsPackSource {
        fn new(root: PathBuf) -> Self {
            // Pre-scan sqpack/<repo> container names so missing-chunk probes never hit the OS.
            let mut known = HashSet::new();
            let mut scanned = false;
            if let Ok(repos) = fs::read_dir(&root) {
                scanned = true;
                for repo in repos.flatten() {
                    let repo_name = repo.file_name();
                    let Some(repo_str) = repo_name.to_str() else {
                        continue;
                    };
                    if let Ok(entries) = fs::read_dir(repo.path()) {
                        for entry in entries.flatten() {
                            if let Some(name) = entry.file_name().to_str() {
                                known.insert(format!("{repo_str}/{name}"));
                            }
                        }
                    }
                }
            }
            Self {
                root,
                known_files: scanned.then_some(known),
            }
        }
    }

    impl PackSource for StdFsPackSource {
        type Error = io::Error;
        type File = StdFsFile;

        fn open(
            &self,
            file: &str,
        ) -> impl Future<Output = std::result::Result<Option<Self::File>, Self::Error>> {
            if let Some(known) = &self.known_files
                && !known.contains(file)
            {
                return ready(Ok(None));
            }
            let path = self.root.join(file);
            let result = match File::open(&path) {
                Ok(f) => f.metadata().map(|m| {
                    Some(StdFsFile {
                        file: Mutex::new(f),
                        len: m.len(),
                    })
                }),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            };
            ready(result)
        }
    }

    /// Native SqPack resource backed by `icexiv_data::sqpack::SqPack`.
    #[derive(Clone)]
    pub struct SqPackResource {
        sqpack: Arc<SqPack<StdFsPackSource>>,
    }

    impl SqPackResource {
        pub fn from_existing(game_dir: impl AsRef<Path>) -> Self {
            let dir = game_dir.as_ref();
            let sqpack_root = if dir.join("sqpack").is_dir() {
                dir.join("sqpack")
            } else if dir.join("game").join("sqpack").is_dir() {
                dir.join("game").join("sqpack")
            } else {
                dir.to_path_buf()
            };
            let sqpack = SqPack::new(StdFsPackSource::new(sqpack_root))
                .with_index_cache(Some(64 * 1024 * 1024));
            Self {
                sqpack: Arc::new(sqpack),
            }
        }

        fn read_sync(&self, path: &str) -> Result<Vec<u8>> {
            let normalized = crate::assets::sqpack::normalize_game_path(path);
            block_on_ready(self.sqpack.read(&normalized)).map_err(|err| match err {
                sqpack::Error::MissingResource(p) | sqpack::Error::MissingFile(p) => {
                    ResourceError::FileNotFound { path: p }
                }
                sqpack::Error::InvalidResourcePath(p) => ResourceError::InvalidPath { path: p },
                sqpack::Error::Source(io_err) => ResourceError::Io(io_err),
                other => ResourceError::Other(other.to_string()),
            })
        }
    }

    impl Resource for SqPackResource {
        fn read(&mut self, path: &str) -> Result<Vec<u8>> {
            self.read_sync(path)
        }

        fn exists(&mut self, path: &str) -> bool {
            self.read_sync(path).is_ok()
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native_sqpack::SqPackResource;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_paths_are_normalized_and_absence_is_typed() {
        let mut source =
            MemoryResource::new(HashMap::from([("CHARA\\test.bin".to_owned(), vec![1, 2])]));
        assert_eq!(source.read("chara/test.bin").unwrap(), vec![1, 2]);
        assert!(matches!(
            source.read("missing"),
            Err(ResourceError::FileNotFound { .. })
        ));
        assert_eq!(source.read_optional("missing").unwrap(), None);
    }

    #[test]
    fn async_resource_batch_distinguishes_optional_and_required() {
        let memory =
            MemoryResource::new(HashMap::from([("chara/a.bin".to_owned(), vec![7, 8, 9])]))
                .into_async();
        let requests = [
            AssetRequest::required("chara/a.bin"),
            AssetRequest::optional("chara/missing.bin"),
            AssetRequest::required("chara/required-missing.bin"),
        ];
        let results = futures_executor::block_on(memory.read_batch(&requests));
        assert_eq!(
            results[0].as_ref().unwrap().as_bytes(),
            Some(&[7, 8, 9][..])
        );
        assert_eq!(results[1].as_ref().unwrap(), &AssetResponse::NotFound);
        assert!(matches!(
            results[2],
            Err(ResourceError::FileNotFound { .. })
        ));
    }

    #[test]
    fn sync_resource_wrapper_implements_async_resource() {
        let wrapped = SyncResource::new(MemoryResource::new(HashMap::from([(
            "chara/b.bin".to_owned(),
            vec![42],
        )])));
        let bytes = futures_executor::block_on(wrapped.read("chara/b.bin")).unwrap();
        assert_eq!(bytes, vec![42]);
    }
}
