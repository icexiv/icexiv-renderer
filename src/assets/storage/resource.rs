//! Backend-independent resource interfaces built on `icexiv-data`.
//! Filesystem, browser handles and network clients belong to callers, not to the parsers.
use std::{collections::HashMap, fmt, io, sync::Arc};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Platform {
    #[default]
    Win32,
    PS3,
    PS4,
}

#[derive(Debug)]
pub enum Error {
    FileNotFound { path: String },
    Io(io::Error),
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FileNotFound { path } => write!(f, "file not found: {path}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub trait Resource {
    fn read(&mut self, path: &str) -> Result<Vec<u8>>;
    fn exists(&mut self, path: &str) -> bool;
    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(
        &mut self, _layer: &str, _requested: &str, _selected: Option<&str>, _candidate: Option<usize>,
    ) {}
    fn platform(&self) -> Platform {
        Platform::Win32
    }
}

pub trait AsyncGameResource {
    type Error: fmt::Display;
    type ReadFuture<'a>: std::future::Future<Output = std::result::Result<Vec<u8>, Self::Error>> + 'a
    where
        Self: 'a;

    fn read<'a>(&'a mut self, path: &'a str) -> Self::ReadFuture<'a>;

    /// `None` means known absence, never permission/I/O/decompression failure.
    fn read_optional<'a>(
        &'a mut self,
        path: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = std::result::Result<Option<Vec<u8>>, Self::Error>>
                + 'a,
        >,
    > {
        Box::pin(async move { self.read(path).await.map(Some) })
    }

    fn platform(&self) -> Platform {
        Platform::Win32
    }
}

/// Immutable bytes usable from native and WASM without an I/O runtime.
#[derive(Clone)]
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
}

impl Resource for MemoryResource {
    fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        self.files
            .get(&crate::assets::sqpack::normalize_game_path(path))
            .cloned()
            .ok_or_else(|| Error::FileNotFound {
                path: path.to_owned(),
            })
    }

    fn exists(&mut self, path: &str) -> bool {
        self.files
            .contains_key(&crate::assets::sqpack::normalize_game_path(path))
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native_sqpack {
    use super::{Error, Resource, Result};
    use icexiv_data::sqpack::{self, PackSource, ReadAt, SqPack};
    use std::collections::HashSet;
    use std::fs::{self, File};
    use std::future::{Future, ready};
    use std::io::{self, Read, Seek, SeekFrom};
    use std::path::{Path, PathBuf};
    use std::pin::pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    fn block_on_ready<F: Future>(fut: F) -> F::Output {
        let mut fut = pin!(fut);
        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(out) => out,
            Poll::Pending => panic!("synchronous SqPack PackSource unexpectedly returned Pending"),
        }
    }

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

    /// Synchronous native SqPack resource backed by `icexiv_data::sqpack::SqPack`.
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
    }

    impl Resource for SqPackResource {
        fn read(&mut self, path: &str) -> Result<Vec<u8>> {
            let normalized = crate::assets::sqpack::normalize_game_path(path);
            block_on_ready(self.sqpack.read(&normalized)).map_err(|err| match err {
                sqpack::Error::MissingResource(p)
                | sqpack::Error::MissingFile(p)
                | sqpack::Error::InvalidResourcePath(p) => Error::FileNotFound { path: p },
                sqpack::Error::Source(io_err) => Error::Io(io_err),
                other => Error::Other(other.to_string()),
            })
        }

        fn exists(&mut self, path: &str) -> bool {
            self.read(path).is_ok()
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
            Err(Error::FileNotFound { .. })
        ));
    }
}
