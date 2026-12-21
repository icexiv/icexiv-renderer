//! CHARA SPM v1. File offsets are in words, GPU offsets in bytes.
pub(crate) const PATH: &str = "common/graphics/chara_shader_param.spm";
pub type ShaderTypes = [[f32; 16]; 32];

// Column hashes in GPU order (LightingType through SubSurfacePower).
const COLUMNS: [u32; 16] = [
    0xe8001a59, 0x8fb53404, 0xf30d1232, 0x41338e94, 0xb1febd21, 0xb7867d05, 0x5c30c2fc, 0x947205d5,
    0x671c995b, 0xf33ff064, 0xa46a47bb, 0xe0d24cb4, 0x85dc1e5c, 0x773ad7fb, 0xa8c99005, 0xd49d56bd,
];

pub fn parse(bytes: &[u8]) -> Option<ShaderTypes> {
    let word = |i: usize| {
        Some(u32::from_le_bytes(
            bytes.get(i * 4..i * 4 + 4)?.try_into().ok()?,
        ))
    };
    if word(0)? != 0x01000000 || bytes.get(4..6)? != [16, 32] {
        return None;
    }
    let columns = (word(1)? >> 16) as usize;
    let rows = (word(2)? & 65535) as usize;
    let data = (word(2)? >> 16) as usize;
    if columns < 8 || rows < columns + 32 || data < rows + 64 {
        return None;
    }
    let mut mapping = [0; 16];
    let mut fields = 0u16;
    for (j, target) in mapping.iter_mut().enumerate() {
        let hash = word(columns + 2 * j)?;
        *target = COLUMNS.iter().position(|&x| x == hash)?;
        fields |= 1 << *target;
    }
    if fields != u16::MAX {
        return None;
    }
    let mut table = [[0.; 16]; 32];
    let mut seen = 0u32;
    for i in 0..32 {
        if word(rows + 2 * i)? != 0xb9fdfb6c {
            return None;
        }
        let id = word(rows + 2 * i + 1)? as usize;
        let row = table.get_mut(id)?;
        if seen & (1 << id) != 0 {
            return None;
        }
        seen |= 1 << id;
        for (j, &k) in mapping.iter().enumerate() {
            let value = word(data + i * 16 + j)?;
            let kind = word(columns + 2 * j + 1)?;
            row[k] = match (k, kind) {
                (0, 2) => match value {
                    0 | 0x417721bb => 0.,
                    0x8b2653b1 => 1.,
                    0x56f16fcb => 2.,
                    0xec8b7389 => 3.,
                    _ => return None,
                },
                (1, 1) => value as f32,
                (2.., 0) => f32::from_bits(value),
                _ => return None,
            };
            if (9..=11).contains(&k) {
                row[k] = row[k] * std::f32::consts::PI / 180.;
            }
            if !row[k].is_finite() {
                return None;
            }
        }
    }
    Some(table)
}

// Retail 7.x CHARA rows 32..48. Remaining records are zero.
pub const fn retail() -> ShaderTypes {
    let mut rows = [[0.; 16]; 32];
    let mut i = 0;
    while i < 17 {
        rows[i] = [
            0.,
            5.,
            0.,
            1.,
            0.,
            0.,
            1.,
            0.,
            0.8,
            13. * std::f32::consts::PI / 180.,
            14. * std::f32::consts::PI / 180.,
            15. * std::f32::consts::PI / 180.,
            0.,
            0.7,
            0.3,
            0.,
        ];
        match i {
            0 | 12 => {
                rows[i][1] = 0.;
                rows[i][3] = 0.;
            }
            1 | 15 => {
                rows[i][1] = 0.;
                rows[i][2] = 0.5;
                rows[i][15] = if i == 1 { 1. } else { 1.3 };
            }
            4 | 5 | 6 | 8 | 13 | 14 => {
                rows[i][3] = 0.5;
                rows[i][12] = [
                    0., 0., 0., 0., 3., 0.6, 1.5, 0., 5., 0., 0., 0., 0., 10., 15.,
                ][i];
            }
            7 => {
                rows[i][2] = 0.2;
                rows[i][15] = 0.5;
                rows[i][3] = 0.;
            }
            9..=11 => {
                rows[i][1] = if i == 11 { 6. } else { 0. };
                rows[i][2] = 1.;
                rows[i][15] = 1.;
                rows[i][7] = if i == 9 { 1. } else { 0. };
                rows[i][3] = if i == 11 { 1. } else { 0. };
            }
            16 => {
                rows[i][1] = 6.;
                rows[i][2] = 0.25;
                rows[i][15] = 0.6;
                rows[i][3] = 0.5;
            }
            _ => {}
        }
        i += 1;
    }
    rows[3][0] = 1.;
    rows[12][0] = 2.;
    rows[15][0] = 3.;
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spm_offsets_hashes_and_truncation() {
        let mut words = vec![0u32; 616];
        words[..3].copy_from_slice(&[0x01000000, 0x82010, 0x680028]);
        for (i, h) in COLUMNS.iter().enumerate() {
            words[8 + i * 2] = *h;
        }
        words[9] = 2;
        words[11] = 1;
        for i in 0..32 {
            words[40 + 2 * i] = 0xb9fdfb6c;
            words[41 + 2 * i] = i as u32;
        }
        words[152] = 0x8b2653b1;
        words[161] = 13f32.to_bits();
        let bytes = bytemuck::cast_slice(&words);
        let rows = parse(bytes).unwrap();
        assert_eq!(rows[3][0], 1.);
        assert_eq!(rows[3][9], retail()[3][9]);
        assert!(parse(&bytes[..2463]).is_none());
    }
    #[test]
    fn retail_character_types() {
        let t = retail();
        assert_eq!([t[1][0], t[3][0], t[12][0], t[15][0]], [0., 1., 2., 3.]);
        assert_eq!([t[1][1], t[1][3], t[3][1], t[3][3]], [0., 1., 5., 1.]);
    }
}
