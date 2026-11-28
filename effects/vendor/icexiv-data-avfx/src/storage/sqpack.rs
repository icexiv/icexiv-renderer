//! SqPack routing and decoding with no filesystem or browser dependency.
use std::collections::HashSet;
use std::io::{Read, Seek};

pub use physis::sqpack::SqPackIndex;

/// Decode an entry from a seekable DAT file, or a window whose entry is at zero.
pub fn read_entry<R: Read + Seek>(
    platform: physis::Platform,
    reader: &mut R,
    offset: u64,
) -> physis::Result<Vec<u8>> {
    physis::sqpack::SqPackData::read_from_reader(platform, reader, offset)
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
        let stem = format!("{category:02x}{expansion:02}{chunk:02}");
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
        let candidates = sqpack_index_candidates_for_path("bg/ex2/test.lgb").unwrap();
        assert_eq!(candidates.len(), 510);
        assert_eq!(candidates[0].index_file, "sqpack/ex2/020200.win32.index");
        assert!(sqpack_index_candidates_for_path("unknown/test").is_none());
    }

    #[test]
    fn truncated_entry_is_an_error() {
        assert!(
            read_entry(
                physis::Platform::Win32,
                &mut std::io::Cursor::new(vec![0; 4]),
                0
            )
            .is_err()
        );
    }

    fn standard_entry(payload: &[u8], compressed: bool, decoded_size: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        for value in [
            32_u32,
            2,
            decoded_size,
            0,
            0,
            1,
            0,
            0,
            16,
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
            read_entry(
                physis::Platform::Win32,
                &mut std::io::Cursor::new(&entry),
                0
            )
            .unwrap(),
            b"hello"
        );
        let mut dat = vec![0_u8; 128];
        dat.extend(entry);
        assert_eq!(
            read_entry(physis::Platform::Win32, &mut std::io::Cursor::new(dat), 128).unwrap(),
            b"hello"
        );
    }

    #[test]
    fn standard_deflate_entry_uses_upstream_decompression() {
        // Raw DEFLATE for the ASCII text "hello"; no zlib wrapper.
        let entry = standard_entry(&[0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00], true, 5);
        assert_eq!(
            read_entry(physis::Platform::Win32, &mut std::io::Cursor::new(entry), 0).unwrap(),
            b"hello"
        );
    }
}
