//! Win32 ElementId tables start with a 16-byte header. The four ASCII
//! version bytes select either ID, XYZ, Euler XYZ and a 16-byte name (0001)
//! or a 32-byte name, ID, XYZ, Euler XYZ and four spare bytes (2101).
use anyhow::{Result, bail, ensure};
const HEADER_BYTES: usize = 16;

/// Parse a character ElementId table. Empty names and duplicate ids are
/// ignored: the first authored record wins, matching the client lookup order.
pub fn points(bytes: &[u8]) -> Result<Vec<crate::assets::avfx::VfxBindPoint>> {
    ensure!(
        bytes.len() >= HEADER_BYTES,
        "EID header is shorter than {HEADER_BYTES} bytes"
    );
    // Current client files use "die\0"; accept the logical "eid\0" spelling too
    // so a future re-serialization cannot make every equip effect silently miss.
    let magic = &bytes[..4];
    ensure!(
        magic == b"die\0" || magic == b"eid\0",
        "unrecognized EID magic"
    );

    let (stride, name_start, name_len, id_at) = match &bytes[4..8] {
        b"0001" => (44, 28, 16, 0),
        b"2101" => (64, 0, 32, 32),
        version => bail!("unsupported EID version {version:?}"),
    };
    let table = &bytes[HEADER_BYTES..];
    let count = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    ensure!(
        count.checked_mul(stride) == Some(table.len()),
        "invalid EID record count"
    );
    let mut result: Vec<crate::assets::avfx::VfxBindPoint> = Vec::new();
    for record in table.chunks_exact(stride) {
        let name_field = &record[name_start..name_start + name_len];
        let name_end = name_field.iter().position(|&b| b == 0).unwrap_or(name_len);
        if name_end == 0 {
            continue;
        }
        let name = std::str::from_utf8(&name_field[..name_end])?;
        if !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b':'))
        {
            continue;
        }
        let id = u32::from_le_bytes(record[id_at..id_at + 4].try_into().unwrap());
        if result.iter().any(|point| point.id == id) {
            continue;
        }
        let float = |offset: usize| {
            f32::from_le_bytes(
                record[id_at + offset..id_at + offset + 4]
                    .try_into()
                    .unwrap(),
            )
        };
        let translate = [float(4), float(8), float(12)];
        let rotate = [float(16), float(20), float(24)];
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
        let mut bytes = vec![0u8; 64];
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
        bytes[..8].copy_from_slice(b"die\x002101");
        bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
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
        bytes[..8].copy_from_slice(b"die\x002101");
        bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
        bytes.extend([0u8; 63]);
        assert!(points(&bytes).is_err());
    }

    #[test]
    fn ignores_duplicate_ids() {
        let mut bytes = vec![0u8; HEADER_BYTES];
        bytes[..8].copy_from_slice(b"die\x002101");
        bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
        bytes.extend(record("n_hara", 18, [1.0, 0.0, 0.0], [0.0; 3]));
        bytes.extend(record("j_kao", 18, [2.0, 0.0, 0.0], [0.0; 3]));
        let points = points(&bytes).unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].parent_bone.as_deref(), Some("n_hara"));
    }
}
