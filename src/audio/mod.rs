//! Device-independent SCD playback. Loop coordinates are frame indices, end exclusive.
use crate::assets::formats::scd::{Wave, half, word};
use anyhow::{Context, Result, bail, ensure};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod audit;
pub mod dsp;
mod hca;
pub mod mix;
mod vorbis;
#[cfg(target_arch = "wasm32")]
mod web;

#[derive(Debug)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: u32,
    /// Interleaved, one frame per group of channels.
    pub samples_f32: Vec<f32>,
    pub loop_start: Option<usize>,
    pub loop_end: Option<usize>,
}

impl Wave<'_> {
    pub fn decode(&self) -> Result<DecodedAudio> {
        let n = self.channels as usize;
        ensure!(self.codec != u32::MAX, "empty SCD wave");
        ensure!(
            (1..=32).contains(&n) && self.sample_rate > 0,
            "invalid audio format"
        );
        let mut points = None;
        let samples_f32 = match self.codec {
            1 => {
                ensure!(self.data.len() % (2 * n) == 0, "incomplete PCM16 frame");
                self.data
                    .chunks_exact(2)
                    .map(|v| i16::from_le_bytes([v[0], v[1]]) as f32 / 32768.)
                    .collect()
            }
            12 => adpcm(self, n)?,
            26 => return hca::decode(self, None),
            6 => vorbis::decode(self, &mut points)?,
            c => bail!("unsupported SCD codec {c}"),
        };
        if self.codec != 6 && self.loop_offsets[1] != 0 {
            points = Some((
                self.loop_offsets[0] as usize,
                usize::try_from(self.loop_offsets[1])?
                    .checked_add(1)
                    .context("loop overflow")?,
            ));
        }
        // Some block-aligned MS-ADPCM exports retain an outer loop end
        // beyond the last encoded frame. MARK carries the sample positions.
        if self.codec == 12
            && points.is_some_and(|(_, hi)| hi > samples_f32.len() / n)
            && let Some(mark) = self.markers
        {
            points = Some((
                word(mark, 8)? as usize,
                (word(mark, 12)? as usize)
                    .checked_add(1)
                    .context("MARK loop overflow")?,
            ));
        }
        if let Some((lo, hi)) = points {
            ensure!(
                lo < hi && hi <= samples_f32.len() / n,
                "invalid audio loop {lo}..{hi} of {}",
                samples_f32.len() / n
            );
        }
        Ok(DecodedAudio {
            sample_rate: self.sample_rate,
            channels: self.channels,
            samples_f32,
            loop_start: points.map(|p| p.0),
            loop_end: points.map(|p| p.1),
        })
    }
}

#[derive(Default, Clone, Copy)]
struct Predictor {
    a: i64,
    b: i64,
    delta: i64,
    last: i64,
    prev: i64,
}
impl Predictor {
    fn next(&mut self, code: u8) -> f32 {
        const ADAPT: [i64; 16] = [
            230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
        ];
        let signed = ((code as i8) << 4) >> 4;
        let prediction = (self.last * self.a + self.prev * self.b) / 256;
        let sample = (prediction + self.delta * i64::from(signed)).clamp(-32768, 32767);
        self.delta = (self.delta * ADAPT[code as usize] / 256).clamp(16, i32::MAX as i64);
        self.prev = self.last;
        self.last = sample;
        sample as f32 / 32768.
    }
}
fn adpcm(w: &Wave<'_>, n: usize) -> Result<Vec<f32>> {
    let f = w.format;
    ensure!(
        n <= 2
            && half(f, 0)? == 2
            && half(f, 2)? as usize == n
            && word(f, 4)? == w.sample_rate
            && half(f, 14)? == 4,
        "invalid MS-ADPCM format"
    );
    let block = half(f, 12)? as usize;
    let frames = half(f, 18)? as usize;
    let count = half(f, 20)? as usize;
    ensure!(
        block >= 7 * n
            && frames * n == 2 * (block - 6 * n)
            && w.data.len() % block == 0
            && f.len() >= 22 + 4 * count,
        "invalid MS-ADPCM block layout"
    );
    let mut out = Vec::new();
    out.try_reserve_exact(
        (w.data.len() / block)
            .checked_mul(frames * n)
            .context("audio size overflow")?,
    )?;
    for bytes in w.data.chunks_exact(block) {
        let mut state = [Predictor::default(); 2];
        for ch in 0..n {
            let index = bytes[ch] as usize;
            ensure!(index < count, "invalid ADPCM predictor");
            state[ch] = Predictor {
                a: half(f, 22 + 4 * index)? as i16 as i64,
                b: half(f, 24 + 4 * index)? as i16 as i64,
                delta: half(bytes, n + 2 * ch)? as i64,
                last: half(bytes, 3 * n + 2 * ch)? as i16 as i64,
                prev: half(bytes, 5 * n + 2 * ch)? as i16 as i64,
            };
        }
        out.extend(state[..n].iter().map(|s| s.prev as f32 / 32768.));
        out.extend(state[..n].iter().map(|s| s.last as f32 / 32768.));
        for &byte in &bytes[7 * n..] {
            out.push(state[0].next(byte >> 4));
            out.push(state[n - 1].next(byte & 15));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::formats::scd::Scd;

    fn wave(
        codec: u32,
        channels: u32,
        format: &'static [u8],
        data: &'static [u8],
    ) -> Wave<'static> {
        Wave {
            codec,
            channels,
            sample_rate: 44100,
            format,
            data,
            flags: 0,
            markers: None,
            loop_offsets: [0; 2],
        }
    }

    #[test]
    fn scd_pcm16_routes_and_rejects_truncation() {
        let mut b = vec![0; 176];
        b[..8].copy_from_slice(b"SEDBSSCF");
        for (pos, value) in [
            (8, 3u32),
            (14, 48),
            (16, 176),
            (48, 65537),
            (52, 1),
            (56, 84),
            (60, 88),
            (80, 96),
            (84, 116),
            (88, 136),
            (96, 1),
            (136, 8),
            (140, 2),
            (144, 44100),
            (148, 1),
            (156, 1),
        ] {
            b[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
        }
        b[168..].copy_from_slice(&[0, 128, 0, 64, 0, 0, 255, 127]);
        let scd = Scd::parse(&b).unwrap();
        let a = scd.wave_for(0, 0).unwrap().decode().unwrap();
        assert_eq!(a.samples_f32, [-1., 0.5, 0., 32767. / 32768.]);
        assert_eq!(a.loop_start.zip(a.loop_end), Some((0, 2)));
        assert!(scd.wave_for(0, 1).is_err());
        for end in 0..b.len() {
            assert!(Scd::parse(&b[..end]).is_err());
        }
        b[88..92].fill(255);
        assert!(Scd::parse(&b).is_err());
    }

    #[test]
    fn scd_ms_adpcm_predictors_and_channel_order() {
        const MONO: &[u8] = &[
            2, 0, 1, 0, 68, 172, 0, 0, 0, 0, 0, 0, 8, 0, 4, 0, 8, 0, 4, 0, 1, 0, 0, 1, 0, 0,
        ];
        const STEREO: &[u8] = &[
            2, 0, 2, 0, 68, 172, 0, 0, 0, 0, 0, 0, 16, 0, 4, 0, 8, 0, 4, 0, 1, 0, 0, 1, 0, 0,
        ];
        let mono = wave(12, 1, MONO, &[0, 16, 0, 8, 0, 4, 0, 0x1f]);
        let stereo = wave(
            12,
            2,
            STEREO,
            &[0, 0, 16, 0, 16, 0, 8, 0, 5, 0, 4, 0, 2, 0, 0x1f, 0xf1],
        );
        let samples = |w: Wave| {
            w.decode()
                .unwrap()
                .samples_f32
                .into_iter()
                .map(|s| (s * 32768.) as i16)
                .collect::<Vec<_>>()
        };
        assert_eq!(samples(mono), [4, 8, 24, 8]);
        let invalid = Wave {
            loop_offsets: [1, 5],
            ..mono
        };
        assert!(invalid.decode().is_err());
        let marked = Wave {
            markers: Some(b"MARK\x10\0\0\0\x01\0\0\0\x03\0\0\0"),
            ..invalid
        }
        .decode()
        .unwrap();
        assert_eq!(marked.loop_start.zip(marked.loop_end), Some((1, 4)));
        assert_eq!(samples(stereo), [4, 2, 8, 5, 24, -11, 8, 5]);
        assert!(wave(12, 1, MONO, &[1; 8]).decode().is_err());
        assert!(wave(12, 1, MONO, &[0; 7]).decode().is_err());
    }

    #[test]
    fn scd_rejects_empty_hca_and_invalid_vorbis() {
        for codec in [u32::MAX, 26, 6] {
            assert!(wave(codec, 2, &[0; 32], &[0; 64]).decode().is_err());
        }
    }
}

fn unmask(bytes: &mut [u8], size: usize, offset: usize) {
    for (i, x) in bytes.iter_mut().enumerate() {
        *x ^= (size & 127) as u8 ^ MASK[(offset + i + (size & 63)) & 255];
    }
}
// Shared SCD Vorbis v3 and HCA format constant, indexed by compressed payload size and byte position.
const MASK: [u8; 256] = [
    0x3A, 0x32, 0x32, 0x32, 0x03, 0x7E, 0x12, 0xF7, 0xB2, 0xE2, 0xA2, 0x67, 0x32, 0x32, 0x22, 0x32,
    0x32, 0x52, 0x16, 0x1B, 0x3C, 0xA1, 0x54, 0x7B, 0x1B, 0x97, 0xA6, 0x93, 0x1A, 0x4B, 0xAA, 0xA6,
    0x7A, 0x7B, 0x1B, 0x97, 0xA6, 0xF7, 0x02, 0xBB, 0xAA, 0xA6, 0xBB, 0xF7, 0x2A, 0x51, 0xBE, 0x03,
    0xF4, 0x2A, 0x51, 0xBE, 0x03, 0xF4, 0x2A, 0x51, 0xBE, 0x12, 0x06, 0x56, 0x27, 0x32, 0x32, 0x36,
    0x32, 0xB2, 0x1A, 0x3B, 0xBC, 0x91, 0xD4, 0x7B, 0x58, 0xFC, 0x0B, 0x55, 0x2A, 0x15, 0xBC, 0x40,
    0x92, 0x0B, 0x5B, 0x7C, 0x0A, 0x95, 0x12, 0x35, 0xB8, 0x63, 0xD2, 0x0B, 0x3B, 0xF0, 0xC7, 0x14,
    0x51, 0x5C, 0x94, 0x86, 0x94, 0x59, 0x5C, 0xFC, 0x1B, 0x17, 0x3A, 0x3F, 0x6B, 0x37, 0x32, 0x32,
    0x30, 0x32, 0x72, 0x7A, 0x13, 0xB7, 0x26, 0x60, 0x7A, 0x13, 0xB7, 0x26, 0x50, 0xBA, 0x13, 0xB4,
    0x2A, 0x50, 0xBA, 0x13, 0xB5, 0x2E, 0x40, 0xFA, 0x13, 0x95, 0xAE, 0x40, 0x38, 0x18, 0x9A, 0x92,
    0xB0, 0x38, 0x00, 0xFA, 0x12, 0xB1, 0x7E, 0x00, 0xDB, 0x96, 0xA1, 0x7C, 0x08, 0xDB, 0x9A, 0x91,
    0xBC, 0x08, 0xD8, 0x1A, 0x86, 0xE2, 0x70, 0x39, 0x1F, 0x86, 0xE0, 0x78, 0x7E, 0x03, 0xE7, 0x64,
    0x51, 0x9C, 0x8F, 0x34, 0x6F, 0x4E, 0x41, 0xFC, 0x0B, 0xD5, 0xAE, 0x41, 0xFC, 0x0B, 0xD5, 0xAE,
    0x41, 0xFC, 0x3B, 0x70, 0x71, 0x64, 0x33, 0x32, 0x12, 0x32, 0x32, 0x36, 0x70, 0x34, 0x2B, 0x56,
    0x22, 0x70, 0x3A, 0x13, 0xB7, 0x26, 0x60, 0xBA, 0x1B, 0x94, 0xAA, 0x40, 0x38, 0x00, 0xFA, 0xB2,
    0xE2, 0xA2, 0x67, 0x32, 0x32, 0x12, 0x32, 0xB2, 0x32, 0x32, 0x32, 0x32, 0x75, 0xA3, 0x26, 0x7B,
    0x83, 0x26, 0xF9, 0x83, 0x2E, 0xFF, 0xE3, 0x16, 0x7D, 0xC0, 0x1E, 0x63, 0x21, 0x07, 0xE3, 0x01,
];
