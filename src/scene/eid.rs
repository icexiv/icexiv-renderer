//! Character `.eid` bind points.
//!
//! Equipment and monster VFX commonly attach to an ElementId defined by the
//! character skeleton, not by the equipment MDL. A `.eid` file starts with a
//! 16-byte header and then fixed 64-byte records:
//!
//! ```text
//! parent bone name [32]
//! element id       u32
//! translate        [f32; 3]
//! rotate           [f32; 3]   // radians, X then Y then Z
//! padding          u32
//! ```
//!
//! The name is the parent bone; the id is the AVFX Binder `BPID`. Keeping the
//! same shape as [`crate::assets::avfx::VfxBindPoint`] lets the existing binder target
//! resolver consume these points without a second coordinate convention.

use anyhow::{Result, ensure};

const HEADER_BYTES: usize = 16;
const RECORD_BYTES: usize = 64;

/// Parse a character ElementId table. Empty names and duplicate ids are
/// ignored: the first authored record wins, matching the client lookup order.
pub fn points(bytes: &[u8]) -> Result<Vec<crate::assets::avfx::VfxBindPoint>> {
    ensure!(
        bytes.len() >= HEADER_BYTES,
        "EID header is shorter than {HEADER_BYTES} bytes"
    );
    ensure!(
        (bytes.len() - HEADER_BYTES) % RECORD_BYTES == 0,
        "EID record table is not a whole number of {RECORD_BYTES}-byte records"
    );
    // Current client files use "die\0"; accept the logical "eid\0" spelling too
    // so a future re-serialization cannot make every equip effect silently miss.
    let magic = &bytes[..4];
    ensure!(
        magic == b"die\0" || magic == b"eid\0",
        "unrecognized EID magic"
    );

    let mut result: Vec<crate::assets::avfx::VfxBindPoint> = Vec::new();
    for record in bytes[HEADER_BYTES..].chunks_exact(RECORD_BYTES) {
        let name_end = record[..32]
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(32);
        if name_end == 0 {
            continue;
        }
        let name = std::str::from_utf8(&record[..name_end])?;
        if !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
        {
            continue;
        }
        let id = u32::from_le_bytes(record[32..36].try_into().unwrap());
        if result.iter().any(|point| point.id == id) {
            continue;
        }
        let float =
            |offset: usize| f32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
        let translate = [float(36), float(40), float(44)];
        let rotate = [float(48), float(52), float(56)];
        ensure!(
            translate.iter().chain(rotate.iter()).all(|v| v.is_finite()),
            "EID record {id} contains a non-finite transform"
        );
        result.push(crate::assets::avfx::VfxBindPoint {
            id,
            parent_bone: Some(name.to_owned()),
            translate,
            rotate,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, id: u32, translate: [f32; 3], rotate: [f32; 3]) -> Vec<u8> {
        let mut bytes = vec![0u8; RECORD_BYTES];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        bytes[32..36].copy_from_slice(&id.to_le_bytes());
        for (index, value) in translate.into_iter().chain(rotate).enumerate() {
            bytes[36 + index * 4..40 + index * 4].copy_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn parses_record_name_as_parent_bone() {
        let mut bytes = vec![0u8; HEADER_BYTES];
        bytes[..4].copy_from_slice(b"die\0");
        bytes.extend(record(
            "j_sebo_c",
            28,
            [0.0, 0.1241, 0.0],
            [-1.8689, -1.5708, 0.0],
        ));
        bytes.extend(record("n_hara", 18, [0.0; 3], [0.0; 3]));
        let points = points(&bytes).unwrap();
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].id, 28);
        assert_eq!(points[0].parent_bone.as_deref(), Some("j_sebo_c"));
        assert_eq!(points[0].translate, [0.0, 0.1241, 0.0]);
        assert_eq!(points[0].rotate, [-1.8689, -1.5708, 0.0]);
    }

    #[test]
    fn rejects_truncated_record_tables() {
        let mut bytes = vec![0u8; HEADER_BYTES];
        bytes[..4].copy_from_slice(b"die\0");
        bytes.extend([0u8; 63]);
        assert!(points(&bytes).is_err());
    }

    #[test]
    fn ignores_duplicate_ids() {
        let mut bytes = vec![0u8; HEADER_BYTES];
        bytes[..4].copy_from_slice(b"die\0");
        bytes.extend(record("n_hara", 18, [1.0, 0.0, 0.0], [0.0; 3]));
        bytes.extend(record("j_kao", 18, [2.0, 0.0, 0.0], [0.0; 3]));
        let points = points(&bytes).unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].parent_bone.as_deref(), Some("n_hara"));
    }
}
