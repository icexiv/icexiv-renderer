//! The effect manager's single-channel procedural noise, used when TC1 is disabled.
use crate::assets::{VfxTextureMipRgba, VfxTextureRgba};
use std::sync::OnceLock;

const SIZE: usize = 256;

fn random_field() -> Vec<f32> {
    // The client's MT19937 variant draws 624 words but twists a 625th
    // sentinel. A standard MT19937 starts diverging at output index 623.
    const PERIOD: usize = 624;
    let mut state = [0u32; PERIOD + 1];
    state[0] = 42;
    for i in 1..PERIOD {
        let prev = state[i - 1];
        state[i] = 1812433253u32
            .wrapping_mul(prev ^ (prev >> 30))
            .wrapping_add(i as u32);
    }
    (0..SIZE * SIZE)
        .map(|index| {
            let i = index % PERIOD;
            if i == 0 {
                for j in 0..state.len() {
                    let bits =
                        (state[j] & 0x80000000) | (state[(j + 1) % state.len()] & 0x7fffffff);
                    state[j] = state[(j + 397) % PERIOD]
                        ^ (bits >> 1)
                        ^ if bits & 1 == 0 { 0 } else { 0x9908b0df };
                }
            }
            let mut value = state[i];
            value ^= value >> 11;
            value ^= (value << 7) & 0x9d2c5680;
            value ^= (value << 15) & 0xefc60000;
            value ^= value >> 18;
            (value as f32 + 0.5) * (1.0 / 4294967296.0)
        })
        .collect()
}

fn base_level() -> Vec<u8> {
    let field = random_field();
    let sample = |x: usize, y: usize| {
        let left = (x + SIZE - 1) % SIZE;
        let above = (y + SIZE - 1) % SIZE;
        (field[y * SIZE + x]
            + field[above * SIZE + x]
            + field[y * SIZE + left]
            + field[above * SIZE + left])
            * 0.25
    };
    let mut red = Vec::with_capacity(SIZE * SIZE);
    for y in 0..SIZE {
        for x in 0..SIZE {
            // The client takes abs() before flooring the two half-texel offsets.
            let left = x.saturating_sub(1);
            let above = y.saturating_sub(1);
            let value =
                (sample(left, above) + sample(left, y) + sample(x, above) + sample(x, y)) * 0.25;
            red.push((value * 255.0) as u8);
        }
    }
    let low = *red.iter().min().unwrap();
    let high = *red.iter().max().unwrap();
    let scale = 255.0 / f32::from(high - low);
    for value in &mut red {
        *value = (f32::from(*value - low) * scale) as u8;
    }
    red
}

pub(super) fn builtin_noise() -> &'static VfxTextureRgba {
    static NOISE: OnceLock<VfxTextureRgba> = OnceLock::new();
    NOISE.get_or_init(|| {
        let mut red = base_level();
        let rgba = |red: &[u8]| red.iter().flat_map(|&r| [r, 0, 0, 255]).collect();
        let mut texture = VfxTextureRgba {
            width: SIZE as u32,
            height: SIZE as u32,
            rgba: rgba(&red),
            source_mip_count: 6,
            ..Default::default()
        };
        let mut width = SIZE;
        while width > 8 {
            let next = width / 2;
            let mut mip = Vec::with_capacity(next * next);
            for y in 0..next {
                for x in 0..next {
                    let p = 2 * (y * width + x);
                    let sum = u16::from(red[p])
                        + u16::from(red[p + 1])
                        + u16::from(red[p + width])
                        + u16::from(red[p + width + 1]);
                    mip.push((sum / 4) as u8);
                }
            }
            texture.mips.push(VfxTextureMipRgba {
                width: next as u32,
                height: next as u32,
                rgba: rgba(&mip),
            });
            red = mip;
            width = next;
        }
        texture
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_six_noise_mips_match_native_r8_texels() {
        // FNV-1a over the R8 plane at each level of the Win32 effect manager's upload.
        let expected = [
            0xa60e7d9d1d471352,
            0xbdc2c217dbd612b0,
            0x6c78f5c4b096e600,
            0x3a3d16ea0fd551f3,
            0x52920ecc604fb6db,
            0xad367ec532363470,
        ];
        let texture = builtin_noise();
        assert_eq!(texture.decoded_mip_count(), 6);
        let levels = std::iter::once((texture.width, texture.height, &texture.rgba))
            .chain(texture.mips.iter().map(|m| (m.width, m.height, &m.rgba)));
        for (level, (w, h, bytes)) in levels.enumerate() {
            assert_eq!((w, h), (256 >> level, 256 >> level));
            assert_eq!(bytes.len(), (w * h * 4) as usize);
            let hash = bytes.chunks_exact(4).fold(0xcbf29ce484222325u64, |h, px| {
                assert_eq!(&px[1..], &[0, 0, 255]);
                (h ^ u64::from(px[0])).wrapping_mul(0x100000001b3)
            });
            assert_eq!(hash, expected[level], "noise mip {level}");
        }
    }
}
