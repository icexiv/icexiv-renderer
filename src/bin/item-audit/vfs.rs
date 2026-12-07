//! Verified reads of the DB's immutable CAS, with one ordered trace per audit target.
use anyhow::{Context, Result, bail, ensure};
use icexiv_renderer::assets::{AsyncResource, ResourceError};
use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Node {
    Leaf {
        entries: HashMap<String, String>,
    },
    Node {
        keys: Vec<String>,
        children: Vec<String>,
    },
}

pub struct Vfs {
    dir: PathBuf,
    root: String,
    nodes: HashMap<String, Node>,
    blobs: IndexMap<String, Rc<Vec<u8>>>,
    bytes: usize,
}

impl Vfs {
    pub fn new(dir: &Path, root: &str) -> Self {
        Self {
            dir: dir.to_owned(),
            root: root.to_owned(),
            nodes: Default::default(),
            blobs: Default::default(),
            bytes: 0,
        }
    }

    fn verified(&self, kind: &str, digest: &str, suffix: &str) -> Result<Vec<u8>> {
        ensure!(
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "Invalid VFS digest: {digest}"
        );
        let path = self
            .dir
            .join(kind)
            .join(&digest[..2])
            .join(format!("{digest}{suffix}"));
        let bytes = fs::read(&path).with_context(|| path.display().to_string())?;
        ensure!(
            super::sha256(&bytes) == digest,
            "Invalid VFS {kind} SHA-256: {digest}"
        );
        Ok(bytes)
    }

    fn lookup(&mut self, path: &str) -> Result<Option<String>> {
        let mut hash = self.root.clone();
        loop {
            if !self.nodes.contains_key(&hash) {
                let node = serde_json::from_slice(&self.verified("index", &hash, ".json")?)?;
                self.nodes.insert(hash.clone(), node);
            }
            match &self.nodes[&hash] {
                Node::Leaf { entries } => return Ok(entries.get(path).cloned()),
                Node::Node { keys, children } => {
                    let index = keys.partition_point(|k| k.as_str() <= path);
                    hash = children
                        .get(index)
                        .context("Invalid VFS child index")?
                        .clone();
                }
            }
        }
    }

    fn blob(&mut self, hash: &str) -> Result<Rc<Vec<u8>>> {
        if let Some(data) = self.blobs.shift_remove(hash) {
            self.blobs.insert(hash.to_owned(), data.clone());
            return Ok(data);
        }
        let data = Rc::new(self.verified("blobs", hash, "")?);
        const LIMIT: usize = 32 << 20;
        if data.len() <= LIMIT {
            while self.bytes + data.len() > LIMIT {
                self.bytes -= self.blobs.shift_remove_index(0).unwrap().1.len();
            }
            self.bytes += data.len();
            self.blobs.insert(hash.to_owned(), data.clone());
        }
        Ok(data)
    }
}

pub struct Trace {
    vfs: Rc<RefCell<Vfs>>,
    events: RefCell<IndexMap<(&'static str, String), Value>>,
    pub choices: RefCell<Vec<Value>>,
}

impl Trace {
    pub fn new(vfs: Rc<RefCell<Vfs>>) -> Self {
        Self {
            vfs,
            events: Default::default(),
            choices: Default::default(),
        }
    }

    pub fn take_events(&self) -> Vec<Value> {
        std::mem::take(&mut *self.events.borrow_mut())
            .into_values()
            .collect()
    }

    fn traced<T>(
        &self,
        op: &'static str,
        path: &str,
        on_found: impl FnOnce(&mut Vfs, &str) -> Result<T>,
    ) -> Result<Option<T>> {
        let path = path.trim().replace('\\', "/").to_lowercase();
        let mut vfs = self.vfs.borrow_mut();
        let result = vfs
            .lookup(&path)
            .and_then(|hash| hash.map(|hash| on_found(&mut vfs, &hash)).transpose());
        let event = match &result {
            Ok(Some(_)) => json!([op, path, if op == "read" { "loaded" } else { "indexed" }]),
            Ok(None) => json!([op, path, "absent"]),
            Err(e) => json!([op, path, "vfs-error", format!("{e:#}")]),
        };
        self.events.borrow_mut().insert((op, path.clone()), event);
        match result {
            Err(e) => bail!("VFS {path}: {e:#}"),
            ok => ok,
        }
    }

    pub fn bytes(&self, path: &str) -> Result<Option<Rc<Vec<u8>>>> {
        self.traced("read", path, Vfs::blob)
    }
    pub fn text(&self, path: &str) -> Result<Option<String>> {
        self.bytes(path)?
            .map(|bytes| Ok(std::str::from_utf8(&bytes)?.to_owned()))
            .transpose()
    }
    pub fn contains(&self, path: &str) -> Result<bool> {
        Ok(self.traced("exists", path, |_, _| Ok(()))?.is_some())
    }
}

impl AsyncResource for Trace {
    async fn read(&self, path: &str) -> Result<Vec<u8>, ResourceError> {
        self.bytes(path)
            .map_err(|e| ResourceError::Other(e.to_string()))?
            .map(|b| (*b).clone())
            .ok_or_else(|| ResourceError::FileNotFound { path: path.into() })
    }
    async fn exists(&self, path: &str) -> Result<bool, ResourceError> {
        self.contains(path)
            .map_err(|e| ResourceError::Other(e.to_string()))
    }
    fn assembly_choice(
        &self,
        layer: &str,
        requested: &str,
        selected: Option<&str>,
        candidate: Option<usize>,
    ) {
        self.choices
            .borrow_mut()
            .push(json!([layer, requested, selected, candidate]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(dir: &Path, kind: &str, suffix: &str, bytes: &[u8]) -> Result<String> {
        let digest = crate::sha256(bytes);
        let bucket = dir.join(kind).join(&digest[..2]);
        fs::create_dir_all(&bucket)?;
        fs::write(bucket.join(format!("{digest}{suffix}")), bytes)?;
        Ok(digest)
    }

    #[test]
    fn probes_distinguish_indexed_missing_and_corrupt_blobs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = "dir/asset";
        let bytes = b"original";
        let digest = store(dir.path(), "blobs", "", bytes)?;
        let leaf = json!({"kind":"leaf", "entries":{path:digest}});
        let leaf = store(dir.path(), "index", ".json", &serde_json::to_vec(&leaf)?)?;
        let root = json!({"kind":"node","keys":[],"children":[leaf]});
        let root = store(dir.path(), "index", ".json", &serde_json::to_vec(&root)?)?;
        let trace = Trace::new(Rc::new(RefCell::new(Vfs::new(dir.path(), &root))));
        assert!(trace.contains(" DIR\\Asset ")?);
        assert!(trace.bytes("missing")?.is_none());
        fs::write(
            dir.path().join("blobs").join(&digest[..2]).join(&digest),
            b"damaged",
        )?;
        assert!(
            trace
                .bytes(path)
                .unwrap_err()
                .to_string()
                .contains("SHA-256")
        );
        let events = trace.take_events();
        assert_eq!(events[0], json!(["exists", path, "indexed"]));
        assert_eq!(events[1], json!(["read", "missing", "absent"]));
        assert_eq!(events[2][2], "vfs-error");
        assert!(trace.take_events().is_empty());
        Ok(())
    }
}
