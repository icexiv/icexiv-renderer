use super::*;
use std::io::Cursor;
use symphonia::core::{formats::TrackType, io::MediaSourceStream};

fn comment(header: &[u8], name: &[u8]) -> Option<usize> {
    let index = header
        .windows(name.len())
        .position(|s| s.eq_ignore_ascii_case(name))?
        + name.len();
    let digits = &header[index..];
    let len = digits.iter().take_while(|b| b.is_ascii_digit()).count();
    std::str::from_utf8(&digits[..len]).ok()?.parse().ok()
}

pub(super) fn decode(w: &Wave<'_>, points: &mut Option<(usize, usize)>) -> Result<Vec<f32>> {
    let f = w.format;
    let seek = word(f, 16)? as usize;
    let len = word(f, 20)? as usize;
    let header = f
        .get(f[1] as usize..)
        .and_then(|b| b.get(seek..))
        .and_then(|b| b.get(..len))
        .context("invalid SCD Vorbis header")?;
    let mut ogg = header.to_vec();
    ogg.extend_from_slice(w.data);
    match f[0] {
        0 | 1 => {}
        2 => ogg[..len].iter_mut().for_each(|x| *x ^= f[2]),
        3 => {
            unmask_v3(&mut ogg, w.data.len())?;
        }
        v => bail!("unknown SCD Vorbis version {v}"),
    }
    ensure!(
        ogg.starts_with(b"OggS")
            && ogg.get(28..35) == Some(b"\x01vorbis")
            && ogg.get(39).copied().map(u32::from) == Some(w.channels)
            && word(&ogg, 40)? == w.sample_rate,
        "SCD/Vorbis format mismatch"
    );
    if w.loop_offsets[1] != 0 {
        // The outer offsets point at compressed pages. The comments are in frames.
        *points = comment(&ogg[..len], b"LoopStart=")
            .zip(comment(&ogg[..len], b"LoopEnd=").and_then(|v| v.checked_add(1)));
        ensure!(points.is_some(), "missing Vorbis loop comments");
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(ogg)), Default::default());
    let mut reader = symphonia::default::get_probe().probe(
        &Default::default(),
        stream,
        Default::default(),
        Default::default(),
    )?;
    let track = reader
        .default_track(TrackType::Audio)
        .context("missing Ogg track")?;
    let id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|c| c.audio())
        .context("missing audio parameters")?;
    let mut decoder =
        symphonia::default::get_codecs().make_audio_decoder(params, &Default::default())?;
    let mut samples = Vec::new();
    while let Some(packet) = reader.next_packet()? {
        if packet.track_id == id {
            let buf = decoder.decode(&packet)?;
            let start = samples.len();
            samples.try_reserve(buf.samples_interleaved())?;
            samples.resize(start + buf.samples_interleaved(), 0.);
            buf.copy_to_slice_interleaved(&mut samples[start..]);
        }
    }
    ensure!(!samples.is_empty(), "empty Vorbis stream");
    Ok(samples)
}

// Some SCD v3 encoders count only the payload when masking header + payload.
// Validate all affected Ogg pages, including any page straddling the cutoff.
// Keep the original checksum and reject the stream if neither layout matches.
fn unmask_v3(ogg: &mut [u8], size: usize) -> Result<()> {
    unmask(ogg, size, 0);
    if !valid_tail(ogg, size) {
        unmask(&mut ogg[size..], size, size);
        ensure!(valid_tail(ogg, size), "invalid SCD Vorbis tail");
    }
    Ok(())
}

fn valid_tail(mut ogg: &[u8], mut cutoff: usize) -> bool {
    use symphonia::core::{checksum::Crc32, io::Monitor};
    while let Some(header) = ogg.get(..27) {
        if !header.starts_with(b"OggS\0") {
            return false;
        }
        let Some(lacing) = ogg.get(27..27 + header[26] as usize) else {
            return false;
        };
        let size = 27 + lacing.len() + lacing.iter().map(|&n| n as usize).sum::<usize>();
        let Some((page, rest)) = ogg.split_at_checked(size) else {
            return false;
        };
        if size > cutoff {
            let mut crc = Crc32::new(0);
            crc.process_buf_bytes(&page[..22]);
            crc.process_buf_bytes(&[0; 4]);
            crc.process_buf_bytes(&page[26..]);
            if crc.crc().to_le_bytes() != header[22..26] {
                return false;
            }
        }
        if rest.is_empty() {
            return header[5] & 4 != 0;
        }
        cutoff = cutoff.saturating_sub(size);
        ogg = rest;
    }
    false
}

#[test]
fn scd_vorbis_mask_length_requires_valid_eos_crc() {
    use symphonia::core::{checksum::Crc32, io::Monitor};
    let mut page = [0; 48];
    page[..4].copy_from_slice(b"OggS");
    page[5] = 4;
    page[26..28].copy_from_slice(&[1, 20]);
    let mut crc = Crc32::new(0);
    crc.process_buf_bytes(&page);
    page[22..26].copy_from_slice(&crc.crc().to_le_bytes());
    for n in [32, 48] {
        let mut data = page;
        unmask(&mut data[..n], 32, 0);
        let mut bad = data;
        bad[30] ^= 1;
        assert!(unmask_v3(&mut bad, 32).is_err());
        unmask_v3(&mut data, 32).unwrap();
        assert_eq!(data, page);
    }
}
