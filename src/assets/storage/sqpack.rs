//! SqPack routing and decoding backed by `icexiv-data` with no filesystem or browser dependency.
use std::collections::HashSet;
use std::future::{Future, ready};
use std::io::{self, Read, Seek, SeekFrom};
use std::pin::pin;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

pub use icexiv_data::sqpack::index::Index as SqPackIndex;
use icexiv_data::sqpack::{PackSource, ReadAt, SqPack};

use super::resource::{ResourceError, Platform, Result};

struct ReaderFile<R> {
    reader: Mutex<R>,
    len: u64,
}

impl<R: Read + Seek> ReadAt for ReaderFile<R> {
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
            let mut reader = self.reader.lock().unwrap_or_else(|e| e.into_inner());
            reader.seek(SeekFrom::Start(offset))?;
            let mut buf = vec![0_u8; length];
            reader.read_exact(&mut buf)?;
            Ok(buf)
        })();
        ready(result)
    }
}

struct SingleDatSource<'a, R> {
    reader: &'a mut R,
    len: u64,
}

struct SingleDatSlot<'a, R>(Mutex<Option<SingleDatSource<'a, R>>>);

impl<'a, R: Read + Seek> PackSource for SingleDatSlot<'a, R> {
    type Error = io::Error;
    type File = ReaderFile<&'a mut R>;

    fn open(
        &self,
        _file: &str,
    ) -> impl Future<Output = std::result::Result<Option<Self::File>, Self::Error>> {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let file = guard.take().map(|src| ReaderFile {
            reader: Mutex::new(src.reader),
            len: src.len,
        });
        ready(Ok(file))
    }
}

/// Decode an entry from a seekable DAT file, or a window whose entry is at zero.
pub fn read_entry<R: Read + Seek>(
    _platform: Platform,
    reader: &mut R,
    offset: u64,
) -> Result<Vec<u8>> {
    let len = reader.seek(SeekFrom::End(0))?;
    let source = SingleDatSlot(Mutex::new(Some(SingleDatSource { reader, len })));
    let sqpack = SqPack::new(source);
    let mut fut = pin!(sqpack.read_entry("dat0", offset));
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(Ok(bytes)) => Ok(bytes),
        Poll::Ready(Err(icexiv_data::sqpack::Error::Source(err))) => Err(ResourceError::Io(err)),
        Poll::Ready(Err(err)) => Err(ResourceError::Other(err.to_string())),
        Poll::Pending => unreachable!("synchronous reader source never pends"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqPackIndexCandidate {
    pub index_file: String,
    pub dat_base: String,
}

pub fn normalize_game_path(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

/// Ordered index/index2 probes, retaining variable-chunk fallback for large
/// categories. This API describes paths; the caller chooses how to fetch them.
pub fn sqpack_index_candidates_for_path(path: &str) -> Option<Vec<SqPackIndexCandidate>> {
    let path = normalize_game_path(path);
    let category = match path.split('/').next()? {
        "common" => 0x00,
        "bgcommon" => 0x01,
        "bg" => 0x02,
        "cut" => 0x03,
        "chara" => 0x04,
        "shader" => 0x05,
        "ui" => 0x06,
        "sound" => 0x07,
        "vfx" => 0x08,
        "ui_script" => 0x09,
        "exd" => 0x0a,
        "game_script" => 0x0b,
        "music" => 0x0c,
        "sqpack_test" => 0x12,
        "debug" => 0x13,
        _ => return None,
    };
    let expansion_number = |repo: &str| -> Option<u8> {
        let number = repo.strip_prefix("ex")?;
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        number.parse().ok()
    };
    let repo = path
        .split('/')
        .nth(1)
        .filter(|repo| expansion_number(repo).is_some())
        .unwrap_or("ffxiv");
    let expansion = expansion_number(repo).unwrap_or(0);
    let last_chunk = if matches!(category, 0x02 | 0x03 | 0x07 | 0x0c) {
        254
    } else {
        0
    };
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for chunk in 0..=last_chunk {
        let stem = format!("{category:02x}{expansion:02}{chunk:02x}");
        for extension in ["index", "index2"] {
            let index_file = format!("sqpack/{repo}/{stem}.win32.{extension}");
            if seen.insert(index_file.clone()) {
                candidates.push(SqPackIndexCandidate {
                    dat_base: format!("sqpack/{repo}/{stem}.win32"),
                    index_file,
                });
            }
        }
    }
    Some(candidates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_base_and_expansion_paths() {
        let candidates = sqpack_index_candidates_for_path("CHARA\\weapon\\test.mdl").unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].index_file, "sqpack/ffxiv/040000.win32.index");
        assert_eq!(candidates[1].index_file, "sqpack/ffxiv/040000.win32.index2");

        let candidates = sqpack_index_candidates_for_path("bg/ex5/test.sgb").unwrap();
        assert_eq!(candidates.len(), 510);
        assert_eq!(candidates[0].index_file, "sqpack/ex5/020500.win32.index");
        assert_eq!(
            candidates.last().unwrap().index_file,
            "sqpack/ex5/0205fe.win32.index2"
        );
    }

    #[test]
    fn truncated_entry_is_an_error() {
        assert!(read_entry(Platform::Win32, &mut io::Cursor::new(vec![0; 4]), 0).is_err());
    }

    fn standard_entry(payload: &[u8], compressed: bool, decoded_size: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let block_size = (16 + payload.len()) as u16;
        // 24-byte EntryHeaderRaw (128-byte aligned entry header, type 2 standard)
        for value in [128_u32, 2, decoded_size, 0, 1, 1] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        // 8-byte block table entry: offset=0, block_size, decompressed_size
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&block_size.to_le_bytes());
        bytes.extend_from_slice(&(decoded_size as u16).to_le_bytes());
        bytes.resize(128, 0);
        // 16-byte block header + payload
        for value in [
            16_u32,
            0,
            if compressed {
                payload.len() as u32
            } else {
                32000
            },
            decoded_size,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(payload);
        bytes
    }

    #[test]
    fn standard_entry_decodes_from_window_or_full_dat_offset() {
        let entry = standard_entry(b"hello", false, 5);
        assert_eq!(
            read_entry(Platform::Win32, &mut io::Cursor::new(&entry), 0).unwrap(),
            b"hello"
        );
        let mut dat = vec![0_u8; 128];
        dat.extend(entry);
        assert_eq!(
            read_entry(Platform::Win32, &mut io::Cursor::new(dat), 128).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn standard_deflate_entry_uses_icexiv_data_decompression() {
        // Raw DEFLATE for the ASCII text "hello"; no zlib wrapper.
        let entry = standard_entry(&[0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], true, 5);
        assert_eq!(
            read_entry(Platform::Win32, &mut io::Cursor::new(entry), 0).unwrap(),
            b"hello"
        );
    }
}
