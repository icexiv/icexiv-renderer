//! Backend-independent resource interfaces. Filesystem, browser handles and
//! network clients belong to callers, not to the parsers.
use std::{collections::HashMap, sync::Arc};

pub use physis::resource::{Resource, SqPackResource};
pub use physis::{Platform, ReadableFile};

pub trait AsyncGameResource {
    type Error: std::fmt::Display;
    type ReadFuture<'a>: std::future::Future<Output = Result<Vec<u8>, Self::Error>> + 'a
    where
        Self: 'a;

    fn read<'a>(&'a mut self, path: &'a str) -> Self::ReadFuture<'a>;

    /// `None` means known absence, never permission/I/O/decompression failure.
    fn read_optional<'a>(
        &'a mut self,
        path: &'a str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<Vec<u8>>, Self::Error>> + 'a>,
    > {
        Box::pin(async move { self.read(path).await.map(Some) })
    }

    fn platform(&self) -> Platform;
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
                    .map(|(path, data)| (crate::sqpack::normalize_game_path(&path), data))
                    .collect(),
            ),
        }
    }
}

impl Resource for MemoryResource {
    fn read(&mut self, path: &str) -> physis::Result<Vec<u8>> {
        self.files
            .get(&crate::sqpack::normalize_game_path(path))
            .cloned()
            .ok_or_else(|| physis::Error::FileNotFound {
                path: path.to_owned(),
            })
    }

    fn exists(&mut self, path: &str) -> bool {
        self.files
            .contains_key(&crate::sqpack::normalize_game_path(path))
    }
}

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
            Err(physis::Error::FileNotFound { .. })
        ));
    }
}
