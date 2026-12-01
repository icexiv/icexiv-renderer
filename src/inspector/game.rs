//! Read-only archive discovery. Index hashes identify entries; the DAT header
//! identifies models, including those for which no logical path is known.
use anyhow::{Context, Result, anyhow, ensure};
use icexiv_data::sqpack::{
    SqPack,
    index::{Index, IndexEntry, IndexHash, IndexKind, Location},
    local::Local,
};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
};

const CATEGORIES: &[&str] = &[
    "common",
    "bgcommon",
    "bg",
    "cut",
    "chara",
    "shader",
    "ui",
    "sound",
    "vfx",
    "ui_script",
    "exd",
    "game_script",
    "music",
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub dat: Arc<str>,
    pub offset: u64,
}

#[derive(Clone, Debug)]
pub struct Asset {
    pub entry: Entry,
    pub label: String,
    pub path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rig {
    pub kind: u8,
    pub id: u16,
}

impl Rig {
    pub fn from_model(path: &str) -> Option<Self> {
        let file = path.rsplit('/').next()?.as_bytes();
        let kind = match file.first()? {
            b'c' => 0,
            b'm' => 1,
            b'd' => 2,
            b'w' => 3,
            _ => return None,
        };
        let id = std::str::from_utf8(file.get(1..5)?).ok()?.parse().ok()?;
        Some(Self { kind, id })
    }

    fn owner(self) -> Option<(String, String)> {
        let (family, prefix) = [
            ("human", 'c'),
            ("monster", 'm'),
            ("demihuman", 'd'),
            ("weapon", 'w'),
        ]
        .get(self.kind as usize)?;
        let code = format!("{prefix}{:04}", self.id);
        Some((format!("chara/{family}/{code}"), code))
    }

    pub fn skeleton(self) -> Option<String> {
        let (root, code) = self.owner()?;
        Some(format!("{root}/skeleton/base/b0001/skl_{code}b0001.sklb"))
    }

    pub fn resident_packages(self) -> Vec<String> {
        let Some((root, _)) = self.owner() else {
            return vec![];
        };
        ["idle", "mount", "action", "move", "battle"]
            .map(|name| format!("{root}/animation/a0001/bt_common/resident/{name}.pap"))
            .into()
    }
}

struct Archive {
    stem: String,
    category: u8,
    repository: u8,
    primary: Option<Index>,
    secondary: Option<Index>,
    primary_names: HashMap<String, IndexEntry>,
}

impl Archive {
    fn entry(&self, loc: Location) -> Entry {
        Entry {
            dat: format!("{}.dat{}", self.stem, loc.dat).into(),
            offset: loc.offset,
        }
    }

    fn find(&self, path: &str) -> Result<Option<Entry>> {
        if let Some(entry) = self.primary_names.get(path) {
            return Ok(entry.location().map(|loc| self.entry(loc)));
        }
        if let Some(index) = &self.secondary
            && let Some(loc) = index.find_path(path)?
        {
            return Ok(Some(self.entry(loc)));
        }
        if let Some(index) = &self.primary {
            match index.find_path(path) {
                Ok(loc) => return Ok(loc.map(|loc| self.entry(loc))),
                // An exact match in the primary synonym table was already checked.
                Err(e) if e.reason == "flagged/synonym index entries not supported" => (),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(None)
    }
}

/// The primary synonym table is not exposed by Index. Each 256-byte record
/// contains the filename/directory hashes, physical location and full name.
fn primary_names(path: &Path) -> Result<HashMap<String, IndexEntry>> {
    let mut file = BufReader::new(File::open(path)?);
    let word = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap());
    file.seek(SeekFrom::Start(12))?;
    let mut number = [0; 4];
    file.read_exact(&mut number)?;
    let header = u64::from(word(&number));
    file.seek(SeekFrom::Start(header + 84))?;
    let mut span = [0; 8];
    file.read_exact(&mut span)?;
    let offset = u64::from(word(&span[..4]));
    let size = word(&span[4..]);
    ensure!(
        size.is_multiple_of(256) && size <= 16 << 20,
        "Invalid primary synonym span"
    );
    ensure!(
        offset + u64::from(size) <= file.get_ref().metadata()?.len(),
        "Truncated primary synonym table"
    );
    file.seek(SeekFrom::Start(offset))?;
    let mut names = HashMap::new();
    let mut row = [0; 256];
    for _ in 0..size / 256 {
        file.read_exact(&mut row)?;
        let filename = word(&row[..4]);
        let directory = word(&row[4..8]);
        let packed = word(&row[8..12]);
        let end = row[16..]
            .iter()
            .position(|&b| b == 0)
            .context("Unterminated primary synonym")?;
        if end == 0 && filename == u32::MAX && directory == u32::MAX && packed == 0 {
            continue;
        }
        let name = std::str::from_utf8(&row[16..16 + end])?.to_ascii_lowercase();
        let (dir, file) = name
            .rsplit_once('/')
            .context("Invalid primary synonym name")?;
        ensure!(
            packed & 1 == 0
                && !crc32fast::hash(dir.as_bytes()) == directory
                && !crc32fast::hash(file.as_bytes()) == filename,
            "Invalid primary synonym record"
        );
        names.insert(
            name,
            IndexEntry {
                hash: IndexHash::Index {
                    directory,
                    filename,
                },
                packed,
            },
        );
    }
    Ok(names)
}

pub struct Game {
    pub root: PathBuf,
    archives: Vec<Archive>,
    rt: tokio::runtime::Runtime,
    sq: SqPack<Local>,
    diagnostics: Vec<String>,
}

pub enum Scan {
    Opened(Arc<Game>),
    Rows {
        models: Vec<Asset>,
        packages: Vec<(Rig, Asset)>,
    },
    Progress(String),
    Warning(String),
    Finished,
}

impl Game {
    pub fn open(path: &Path) -> Result<Self> {
        let root = [
            path.to_owned(),
            path.join("sqpack"),
            path.join("game/sqpack"),
        ]
        .into_iter()
        .find(|p| p.join("ffxiv").is_dir())
        .context("Select an FFXIV installation, game directory, or game/sqpack directory")?
        .canonicalize()?;
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let sq = SqPack::new(rt.block_on(Local::new(&root))?).with_max_read_bytes(Some(128 << 20));
        let mut archives = Vec::new();
        let mut diagnostics = Vec::new();
        for repo in fs::read_dir(&root)? {
            let repo = repo?;
            let name = repo.file_name().to_string_lossy().into_owned();
            let repository = if name == "ffxiv" {
                0
            } else if let Some(id) = name.strip_prefix("ex").and_then(|s| s.parse::<u8>().ok()) {
                id
            } else {
                continue;
            };
            let mut stems = BTreeMap::new();
            let files = match fs::read_dir(repo.path()) {
                Ok(files) => files,
                Err(e) => {
                    diagnostics.push(format!("{}: {e}", repo.path().display()));
                    continue;
                }
            };
            for file in files {
                let file = file?;
                let name = file.file_name();
                let Some((stem, ext)) = name.to_str().and_then(|s| s.rsplit_once('.')) else {
                    continue;
                };
                if stem.len() != 12
                    || !stem.ends_with(".win32")
                    || !stem.as_bytes()[..6].iter().all(u8::is_ascii_hexdigit)
                {
                    continue;
                }
                let data_file = ext
                    .strip_prefix("dat")
                    .is_some_and(|s| s.parse::<u8>().is_ok());
                if matches!(ext, "index" | "index2") || data_file {
                    let (primary, secondary) =
                        stems.entry(stem.to_owned()).or_insert((false, false));
                    *primary |= ext == "index";
                    *secondary |= ext == "index2";
                }
            }
            for (stem, (primary, secondary)) in stems {
                if !primary && !secondary {
                    diagnostics.push(format!("{name}/{stem}: DAT without a corresponding index"));
                    continue;
                }
                let category = u8::from_str_radix(&stem[..2], 16)?;
                let stem = format!("{name}/{stem}");
                let mut load = |ext, kind| {
                    let path = format!("{stem}.{ext}");
                    rt.block_on(sq.read_index(&path, kind))
                        .map_err(|e| diagnostics.push(format!("{path}: {e}")))
                        .ok()
                };
                let primary = primary.then(|| load("index", IndexKind::Index)).flatten();
                let secondary = secondary
                    .then(|| load("index2", IndexKind::Index2))
                    .flatten();
                if primary.is_none() && secondary.is_none() {
                    continue;
                }
                let primary_names = if primary
                    .as_ref()
                    .is_some_and(|i| i.entries().any(IndexEntry::is_synonym))
                {
                    let path = root.join(format!("{stem}.index"));
                    primary_names(&path).unwrap_or_else(|e| {
                        diagnostics.push(format!("{}: {e:#}", path.display()));
                        HashMap::new()
                    })
                } else {
                    HashMap::new()
                };
                archives.push(Archive {
                    primary,
                    secondary,
                    primary_names,
                    stem,
                    category,
                    repository,
                });
            }
        }
        ensure!(
            !archives.is_empty(),
            "No readable Win32 SqPack index files in {}. {}",
            root.display(),
            diagnostics.join("; ")
        );
        // Character models and motion are useful immediately, while the rest of the installation is scanned.
        archives.sort_by_key(|a| (a.category != 4, a.stem.clone()));
        Ok(Self {
            root,
            archives,
            rt,
            sq,
            diagnostics,
        })
    }

    pub fn locate(&self, path: &str) -> Result<Option<Entry>> {
        let path = path.trim_start_matches('/').to_ascii_lowercase();
        let mut parts = path.split('/');
        let category = match parts.next() {
            Some("sqpack_test") => 0x12,
            Some("debug") => 0x13,
            Some(name) => match CATEGORIES.iter().position(|&c| c == name) {
                Some(i) => i as u8,
                None => return Ok(None),
            },
            None => return Ok(None),
        };
        let repository = parts
            .next()
            .and_then(|s| s.strip_prefix("ex"))
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        for archive in self
            .archives
            .iter()
            .filter(|a| a.category == category && a.repository == repository)
        {
            if let Some(entry) = archive.find(&path)? {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    pub fn read(&self, entry: &Entry) -> Result<Vec<u8>> {
        self.rt
            .block_on(self.sq.read_entry(&entry.dat, entry.offset))
            .with_context(|| format!("{} @ {:#x}", entry.dat, entry.offset))
    }

    pub fn named(&self, path: &str) -> Result<Asset> {
        let path = path.trim().trim_start_matches('/').to_ascii_lowercase();
        let entry = self
            .locate(&path)?
            .with_context(|| format!("Not in this installation: {path}"))?;
        Ok(Asset {
            entry,
            label: path.clone(),
            path: Some(path),
        })
    }

    pub fn scan(&self, paths: Option<&Path>, mut send: impl FnMut(Scan) -> bool) -> Result<()> {
        for message in &self.diagnostics {
            if !send(Scan::Warning(message.clone())) {
                return Ok(());
            }
        }
        let mut names = HashMap::new();
        if let Some(path) = paths {
            let result = (|| -> Result<()> {
                for line in BufReader::new(File::open(path)?).lines() {
                    let name = line?.trim().trim_start_matches('/').to_ascii_lowercase();
                    if (name.ends_with(".mdl") || name.ends_with(".pap"))
                        && let Some(entry) = self.locate(&name)?
                    {
                        names.insert(entry, name);
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                send(Scan::Warning(format!("{}: {e:#}", path.display())));
            }
        }
        for (i, archive) in self.archives.iter().enumerate() {
            let progress = format!("{}/{}  {}", i + 1, self.archives.len(), archive.stem);
            if !send(Scan::Progress(progress.clone())) {
                break;
            }
            let mut rows = BTreeMap::<u32, IndexHash>::new();
            let mut named = HashMap::new();
            if let Some(index) = &archive.primary {
                let mut folders = HashMap::<u32, Vec<(u32, u32)>>::new();
                for e in index.entries() {
                    if e.is_synonym() {
                        continue;
                    }
                    rows.insert(e.packed, e.hash);
                    if archive.category == 4
                        && let IndexHash::Index {
                            directory,
                            filename,
                        } = e.hash
                    {
                        folders
                            .entry(directory)
                            .or_default()
                            .push((filename, e.packed));
                    }
                }
                if !folders.is_empty() {
                    character_names(&folders, &mut named);
                }
                for (path, entry) in &archive.primary_names {
                    rows.insert(entry.packed, entry.hash);
                    named.insert(entry.packed, path.clone());
                }
            }
            if let Some(index) = &archive.secondary {
                for e in index.entries().filter(|e| !e.is_synonym()) {
                    rows.insert(e.packed, e.hash);
                }
                for r in index
                    .collision_records()
                    .into_iter()
                    .flatten()
                    .filter(|r| !r.is_sentinel())
                {
                    rows.insert(r.packed(), IndexHash::Index2(r.hash()));
                    named.insert(r.packed(), String::from_utf8_lossy(r.path()).into_owned());
                }
            }
            // Keep one cursor per DAT; packed order visits offsets monotonically within each DAT.
            let mut files = HashMap::new();
            let mut models = Vec::new();
            let mut packages = Vec::new();
            let mut errors = 0usize;
            for (n, (packed, hash)) in rows.into_iter().enumerate() {
                if n % 4096 == 0
                    && !send(Scan::Rows {
                        models: std::mem::take(&mut models),
                        packages: std::mem::take(&mut packages),
                    })
                {
                    return Ok(());
                }
                let loc = IndexEntry { hash, packed }
                    .location()
                    .expect("unflagged location");
                let (dat, file) = files.entry(loc.dat).or_insert_with(|| {
                    let dat: Arc<str> = format!("{}.dat{}", archive.stem, loc.dat).into();
                    let file = File::open(self.root.join(&*dat));
                    if let Err(e) = &file {
                        send(Scan::Warning(format!("{dat}: {e}")));
                    }
                    (dat, file.ok().map(BufReader::new))
                });
                let Some(file) = file else { continue };
                let entry = Entry {
                    dat: dat.clone(),
                    offset: loc.offset,
                };
                let path = names.remove(&entry).or_else(|| named.remove(&packed));
                let motion = matches!(archive.category, 3 | 4)
                    || path.as_deref().is_some_and(|p| p.ends_with(".pap"));
                let kind = match classify(file, loc.offset, motion) {
                    Ok(Some(kind)) => kind,
                    Ok(None) => continue,
                    Err(e) => {
                        if errors == 0 {
                            send(Scan::Warning(format!("{dat} @ {:#x}: {e}", loc.offset)));
                        }
                        errors += 1;
                        continue;
                    }
                };
                let label = path.clone().unwrap_or_else(|| {
                    let id = match hash {
                        IndexHash::Index2(h) => format!("{h:08x}"),
                        IndexHash::Index {
                            directory,
                            filename,
                        } => format!("{directory:08x}:{filename:08x}"),
                    };
                    match &kind {
                        Kind::Model => format!("{dat}  #{id}"),
                        Kind::Pap(_, clip) => format!("{clip}  #{id}"),
                    }
                });
                let asset = Asset { entry, path, label };
                match kind {
                    Kind::Model => models.push(asset),
                    Kind::Pap(rig, _) => packages.push((rig, asset)),
                }
            }
            if errors != 0 {
                send(Scan::Warning(format!(
                    "{progress}: {errors} unreadable entry headers"
                )));
            }
            if !send(Scan::Rows { models, packages }) {
                break;
            }
        }
        Ok(())
    }
}

enum Kind {
    Model,
    Pap(Rig, String),
}

fn classify(file: &mut BufReader<File>, offset: u64, motion: bool) -> Result<Option<Kind>> {
    file.seek(SeekFrom::Start(offset))?;
    let mut header = [0; 32];
    file.read_exact(&mut header)?;
    let word = |at| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    match word(4) {
        3 => return Ok(Some(Kind::Model)),
        2 if motion && word(20) > 0 && word(8) >= 26 => (),
        _ => return Ok(None),
    }
    // Only inspect the logical prefix of the first standard block. Full extraction
    // on selection goes through SqPack's checked entry decoder.
    let block = offset
        .checked_add(word(0) as u64 + word(24) as u64)
        .ok_or_else(|| anyhow!("block offset overflow"))?;
    file.seek(SeekFrom::Start(block))?;
    let mut h = [0; 16];
    file.read_exact(&mut h)?;
    let size = u32::from_le_bytes(h[..4].try_into()?);
    let stored = u32::from_le_bytes(h[8..12].try_into()?);
    let decoded = u32::from_le_bytes(h[12..].try_into()?);
    ensure!(
        size == 16 && decoded <= 65535 && stored <= 65535,
        "invalid first block"
    );
    if decoded < 26 {
        return Ok(None);
    }
    let mut buf = [0u8; 64];
    let len = buf.len().min(decoded as usize);
    if stored == 32000 {
        file.read_exact(&mut buf[..len])?;
    } else {
        flate2::read::DeflateDecoder::new(file.take(u64::from(stored)))
            .read_exact(&mut buf[..len])?;
    }
    if &buf[..4] != b"pap " {
        return Ok(None);
    }
    let rig = Rig {
        id: u16::from_le_bytes(buf[10..12].try_into()?),
        kind: buf[12],
    };
    let start = u32::from_le_bytes(buf[14..18].try_into()?) as usize;
    let first = buf[..len].get(start..).unwrap_or_default();
    let first = first
        .iter()
        .take(32)
        .copied()
        .take_while(|&c| c != 0)
        .collect::<Vec<_>>();
    Ok(Some(Kind::Pap(
        rig,
        String::from_utf8_lossy(&first).into_owned(),
    )))
}

/// Label common character paths by matching both hashes. This never decides
/// which entries are listed: noncanonical bodies, expansion and world assets
/// still enter the inventory through their physical type.
fn character_names(folders: &HashMap<u32, Vec<(u32, u32)>>, names: &mut HashMap<u32, String>) {
    let hash = |s: &str| !crc32fast::hash(s.as_bytes());
    let mut folder = |dir: String, candidates: &dyn Fn() -> Vec<String>| {
        if let Some(files) = folders.get(&hash(&dir)) {
            for name in candidates() {
                let crc = hash(&name);
                if let Some(&(_, packed)) = files.iter().find(|(h, _)| *h == crc) {
                    names.insert(packed, format!("{dir}/{name}"));
                }
            }
        }
    };
    let races: Vec<_> = (1..=18).flat_map(|r| [r * 100 + 1, r * 100 + 4]).collect();
    for id in 1..=9999 {
        for (family, prefix, slots) in [
            ("equipment", 'e', &["met", "top", "glv", "dwn", "sho"][..]),
            ("accessory", 'a', &["ear", "nek", "wrs", "rir", "ril"][..]),
        ] {
            folder(format!("chara/{family}/{prefix}{id:04}/model"), &|| {
                races
                    .iter()
                    .flat_map(|r| {
                        slots
                            .iter()
                            .map(move |slot| format!("c{r:04}{prefix}{id:04}_{slot}.mdl"))
                    })
                    .collect()
            });
        }
        for (family, p, part, b) in [
            ("monster", 'm', "body", 'b'),
            ("weapon", 'w', "body", 'b'),
            ("demihuman", 'd', "equipment", 'e'),
        ] {
            for body in 1..=5 {
                let stem = format!("{p}{id:04}{b}{body:04}");
                folder(
                    format!("chara/{family}/{p}{id:04}/obj/{part}/{b}{body:04}/model"),
                    &|| {
                        if p == 'd' {
                            ["met", "top", "glv", "dwn", "sho"]
                                .map(|s| format!("{stem}_{s}.mdl"))
                                .into()
                        } else {
                            vec![format!("{stem}.mdl")]
                        }
                    },
                );
            }
        }
    }
    for race in races {
        for part in 1..=500 {
            for (family, p, slot) in [
                ("hair", 'h', "_hir"),
                ("face", 'f', "_fac"),
                ("body", 'b', "_top"),
                ("tail", 't', "_til"),
                ("zear", 'z', "_zer"),
            ] {
                folder(
                    format!("chara/human/c{race:04}/obj/{family}/{p}{part:04}/model"),
                    &|| vec![format!("c{race:04}{p}{part:04}{slot}.mdl")],
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn index(table: &[u8], synonyms: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 256];
        bytes[..8].copy_from_slice(b"SqPack\0\0");
        for (at, value) in [
            (12, 128),
            (16, 1),
            (20, 2),
            (128, 128),
            (132, 1),
            (136, 256),
            (140, table.len() as u32),
            (212, 256 + table.len() as u32),
            (216, synonyms.len() as u32),
        ] {
            put(&mut bytes, at, value);
        }
        bytes.extend(table);
        bytes.extend(synonyms);
        bytes
    }

    #[test]
    fn installation_scan_keeps_physical_models_and_matches_compressed_paps() -> Result<()> {
        let install = tempfile::tempdir()?;
        let root = install.path().join("game/sqpack");
        fs::create_dir_all(root.join("ffxiv"))?;
        fs::create_dir_all(root.join("ex5"))?;
        // An expansion with only a primary index, including a real synonym target.
        let path = "bg/ex5/demo/model/named.mdl";
        let (dir, file) = path.rsplit_once('/').unwrap();
        let mut table = [0; 32];
        put(&mut table, 0, !crc32fast::hash(file.as_bytes()));
        put(&mut table, 4, !crc32fast::hash(dir.as_bytes()));
        put(&mut table, 8, 1);
        put(&mut table, 24, 32); // anonymous MDL @ 256
        let mut collision = [0; 256];
        collision[..8].copy_from_slice(&table[..8]);
        put(&mut collision, 8, 16); // named MDL @ 128
        collision[16..16 + path.len()].copy_from_slice(path.as_bytes());
        fs::write(
            root.join("ex5/020500.win32.index"),
            index(&table, &collision),
        )?;
        let mut dat = vec![0; 512];
        put(&mut dat, 132, 3);
        put(&mut dat, 260, 3);
        fs::write(root.join("ex5/020500.win32.dat0"), dat)?;

        // A standard entry's first compressed block contains the PAP header and first record.
        let mut pap = [0; 66];
        pap[..4].copy_from_slice(b"pap ");
        pap[10..12].copy_from_slice(&17u16.to_le_bytes());
        pap[12] = 1;
        put(&mut pap, 14, 26);
        pap[26..30].copy_from_slice(b"idle");
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
        encoder.write_all(&pap)?;
        let compressed = encoder.finish()?;
        let mut dat = vec![0; 176];
        for (at, v) in [
            (128, 32),
            (132, 2),
            (136, 66),
            (148, 1),
            (160, 16),
            (168, compressed.len() as u32),
            (172, 66),
        ] {
            put(&mut dat, at, v);
        }
        dat.extend(compressed);
        fs::write(root.join("ffxiv/040000.win32.dat0"), dat)?;
        let mut row = [0; 8];
        put(&mut row, 4, 16);
        fs::write(root.join("ffxiv/040000.win32.index2"), index(&row, &[]))?;

        let game = Game::open(install.path())?;
        let named = game.named(path)?;
        let mut models = Vec::new();
        let mut packages = Vec::new();
        game.scan(None, |event| {
            match event {
                Scan::Rows {
                    models: m,
                    packages: p,
                } => {
                    models.extend(m);
                    packages.extend(p);
                }
                Scan::Warning(message) => panic!("{message}"),
                _ => (),
            }
            true
        })?;
        assert_eq!(models.len(), 2);
        assert!(
            models
                .iter()
                .any(|a| a.entry == named.entry && a.path.as_deref() == Some(path))
        );
        assert!(
            models
                .iter()
                .any(|a| a.entry.offset == 256 && a.path.is_none())
        );
        assert_eq!(packages.len(), 1);
        assert_eq!(packages[0].0, Rig { kind: 1, id: 17 });
        assert!(packages[0].1.label.starts_with("idle"));
        Ok(())
    }

    #[test]
    fn paired_indexes_count_once_and_a_damaged_archive_does_not_hide_healthy_models() -> Result<()>
    {
        let root = tempfile::tempdir()?;
        let repo = root.path().join("ffxiv");
        fs::create_dir(&repo)?;
        let path = "bgcommon/demo/model/piece.mdl";
        let (dir, file) = path.rsplit_once('/').unwrap();
        let mut primary = [0; 16];
        put(&mut primary, 0, !crc32fast::hash(file.as_bytes()));
        put(&mut primary, 4, !crc32fast::hash(dir.as_bytes()));
        put(&mut primary, 8, 16);
        let mut secondary = [0; 8];
        put(&mut secondary, 0, !crc32fast::hash(path.as_bytes()));
        put(&mut secondary, 4, 16);
        let mut dat = [0; 256];
        put(&mut dat, 132, 3);
        fs::write(repo.join("010000.win32.index"), index(&primary, &[]))?;
        fs::write(repo.join("010000.win32.index2"), index(&secondary, &[]))?;
        fs::write(repo.join("010000.win32.dat0"), dat)?;
        fs::write(repo.join("020000.win32.index"), b"truncated")?;
        fs::write(repo.join("020000.win32.index2"), index(&secondary, &[]))?;
        fs::write(repo.join("020000.win32.dat0"), dat)?;
        fs::write(repo.join("020001.win32.dat0"), dat)?;
        let names = root.path().join("paths.txt");
        fs::write(&names, path)?;
        let game = Game::open(root.path())?;
        let mut models = Vec::new();
        let mut warnings = Vec::new();
        game.scan(Some(&names), |event| {
            match event {
                Scan::Rows { models: rows, .. } => models.extend(rows),
                Scan::Warning(message) => warnings.push(message),
                _ => (),
            }
            true
        })?;
        assert_eq!(models.len(), 2);
        let named = game.named(path)?;
        assert!(
            models
                .iter()
                .any(|m| m.entry == named.entry && m.path.as_deref() == Some(path))
        );
        assert!(
            models
                .iter()
                .any(|m| m.entry.dat.ends_with("020000.win32.dat0") && m.path.is_none())
        );
        assert!(warnings.iter().any(|s| s.contains("020000.win32.index:")));
        assert!(
            warnings
                .iter()
                .any(|s| s.contains("020001.win32: DAT without"))
        );
        Ok(())
    }
}
