//! CRI HCA in SCD. Decoder, tables and helpers adapted from cridecoder
//! 3ae6eaec3e528ba5494368adea0cf5833ab6ae81 (MIT, see LICENSE).
//! https://github.com/seiunx-dev/cridecoder/tree/3ae6eaec3e528ba5494368adea0cf5833ab6ae81/src/hca
//! Only the sequential f32 path is used, with safe scalar IMDCT and heap channels.
use super::*;
mod ath;
mod bitreader;
mod cipher;
mod decoder;
mod imdct;
mod tables;

impl Wave<'_> {
    /// Supply the effective HCA keycode for type 56 streams.
    pub fn decode_hca_with_key(&self, key: u64) -> Result<DecodedAudio> {
        ensure!(self.codec == 26, "expected SCD HCA");
        decode(self, Some(key))
    }
}

pub(super) fn header(w: &Wave<'_>, key: Option<u64>) -> Result<decoder::ClHca> {
    let len = half(w.format, 2)? as usize;
    let h = w
        .format
        .get(w.format[1] as usize..)
        .and_then(|s| s.get(..len))
        .context("short SCD HCA header")?;
    let mut d = decoder::ClHca::new();
    d.set_key(key.unwrap_or_default());
    d.decode_header(h)?;
    ensure!(d.ciph_type != 56 || d.keycode != 0, "missing HCA key");
    ensure!(
        d.channels == w.channels
            && d.sample_rate == w.sample_rate
            && d.header_size as usize == len
            && d.frame_size == half(w.format, 4)? as u32,
        "SCD/HCA format mismatch"
    );
    ensure!(
        d.frame_size > 0
            && u64::from(d.frame_size) * u64::from(d.frame_count) == w.data.len() as u64,
        "invalid HCA payload length"
    );
    Ok(d)
}

pub(super) fn decode(w: &Wave<'_>, key: Option<u64>) -> Result<DecodedAudio> {
    let mut d = header(w, key)?;
    let delay = d.encoder_delay as u64;
    let frame = |block: u64, extra: i64| -> Result<usize> {
        Ok(usize::try_from(
            (block * 1024)
                .checked_add_signed(extra)
                .and_then(|n| n.checked_sub(delay))
                .context("invalid HCA trim")?,
        )?)
    };
    let count = frame(d.frame_count.into(), -i64::from(d.encoder_padding))?;
    ensure!(count > 0, "empty HCA");
    let mut points = None;
    if d.loop_flag {
        let start = frame(d.loop_start_frame.into(), d.loop_start_delay.into())?;
        let end = frame(d.loop_end_frame as u64 + 1, -i64::from(d.loop_end_padding))?;
        ensure!(start < end && end <= count, "invalid HCA loop");
        points = Some((start, end));
    }
    let n = d.channels as usize;
    let mut pcm = Vec::new();
    let size = count.checked_mul(n).context("HCA too large")?;
    pcm.try_reserve_exact(size)?;
    let mut samples = vec![0.; decoder::HCA_SAMPLES_PER_FRAME * n];
    let mut buf = vec![0; d.frame_size as usize];
    let mut skip = delay as usize * n;
    // SCD applies its own XOR starting *after* the unmasked HCA header.
    let mut offset = d.header_size as usize;
    for (i, block) in w.data.chunks_exact(buf.len()).enumerate() {
        buf.copy_from_slice(block);
        unmask(&mut buf, w.data.len(), offset);
        offset += block.len();
        d.decode_block(&mut buf)
            .with_context(|| format!("HCA block {i}"))?;
        d.read_samples(&mut samples);
        let start = skip.min(samples.len());
        skip -= start;
        pcm.extend(
            samples[start..]
                .iter()
                .take(size - pcm.len())
                .map(|v| v * d.rva_volume),
        );
    }
    ensure!(
        pcm.len() == size && pcm.iter().all(|x| x.is_finite()),
        "invalid HCA output"
    );
    Ok(DecodedAudio {
        sample_rate: d.sample_rate,
        channels: d.channels,
        samples_f32: pcm,
        loop_start: points.map(|p| p.0),
        loop_end: points.map(|p| p.1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(data: &mut [u8]) {
        let (body, crc) = data.split_at_mut(data.len() - 2);
        crc.copy_from_slice(&decoder::crc16_checksum(body).to_be_bytes());
    }

    #[test]
    fn hca_single_band_ciphers_crc_and_loop_trim() -> Result<()> {
        let mut reference = None;
        for kind in [0u8, 1, 56] {
            let mut format = [0; 120];
            format[..6].copy_from_slice(&[2, 24, 96, 0, 32, 0]);
            let h = &mut format[24..];
            h[..24].copy_from_slice(b"HCA\0\x02\0\0\x60fmt\0\x01\0\xac\x44\0\0\0\x01\0\x10\0\x08");
            h[24..40].copy_from_slice(b"comp\0\x20\x01\x0f\x01\x01\x01\x01\0\0\0\0");
            h[40..44].copy_from_slice(b"loop");
            h[52..56].copy_from_slice(&[0, 32, 0, 16]);
            h[56..60].copy_from_slice(b"ciph");
            h[61] = kind;
            seal(h);
            // Absolute scale factor 63, one non-zero positive spectral coefficient.
            let mut block = [0; 32];
            block[..7].copy_from_slice(&[255, 255, 0, 0, 0xdf, 0xa0, 0]);
            let key = 0x12345678;
            let mut table = [0; 256];
            cipher::cipher_init(&mut table, kind.into(), key);
            for x in &mut block {
                *x = table.iter().position(|v| v == x).unwrap() as u8;
            }
            seal(&mut block);
            unmask(&mut block, 32, 96);
            let wave = Wave {
                channels: 1,
                sample_rate: 44100,
                codec: 26,
                loop_offsets: [0; 2],
                flags: 0,
                markers: None,
                format: &format,
                data: &block,
            };
            if kind == 56 {
                assert!(wave.decode().is_err());
            }
            let decoded = wave.decode_hca_with_key(key)?;
            assert_eq!(decoded.loop_start.zip(decoded.loop_end), Some((16, 992)));
            assert_eq!(decoded.samples_f32.len(), 1000);
            assert!(decoded.samples_f32.iter().any(|x| x.abs() > 0.001));
            if let Some(ref pcm) = reference {
                assert_eq!(pcm, &decoded.samples_f32);
            }
            reference = Some(decoded.samples_f32);
            let mut corrupt = block;
            corrupt[8] ^= 1;
            assert!(
                Wave {
                    data: &corrupt,
                    ..wave
                }
                .decode_hca_with_key(key)
                .is_err()
            );
        }
        Ok(())
    }
}
