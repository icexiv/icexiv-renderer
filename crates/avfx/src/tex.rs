//! Decode an ATEX image plane with the TEX format and layout rules from icexiv-data.
use half::f16;
use icexiv_data::tex::{Format, Header, Surface};

const MAX_DECODE_OUTPUT_BYTES: usize = 256 * 1024 * 1024;

/// Describe an individual face at this mip. The ATEX adapter can retain earlier
/// levels when a later offset in the source header is missing or truncated.
pub(crate) fn plane_header(format: u32, width: u16, height: u16) -> Option<Header> {
    let mut header = [0_u8; 80];
    header[0..4].copy_from_slice(&0x0080_0000_u32.to_le_bytes());
    header[4..8].copy_from_slice(&format.to_le_bytes());
    header[8..10].copy_from_slice(&width.to_le_bytes());
    header[10..12].copy_from_slice(&height.to_le_bytes());
    header[12..14].copy_from_slice(&1_u16.to_le_bytes());
    header[14] = 1;
    header[28..32].copy_from_slice(&80_u32.to_le_bytes());
    Header::parse(&header).ok()
}

pub(crate) fn rgba8(surface: Surface<'_>) -> Option<Vec<u8>> {
    let mut rgba = surface.decode_rgba8(MAX_DECODE_OUTPUT_BYTES).ok()?;
    match surface.format() {
        Format::A8 => {
            for px in rgba.chunks_exact_mut(4) {
                px.fill(px[3]);
            }
        }
        Format::Bc4 => {
            for px in rgba.chunks_exact_mut(4) {
                px[3] = px[0];
            }
        }
        _ => {}
    }
    Some(rgba)
}

pub(crate) fn rgba16f(surface: Surface<'_>) -> Option<Vec<u8>> {
    if surface.format() == Format::R16G16B16A16F {
        let bytes = surface.data();
        return (bytes.len() <= MAX_DECODE_OUTPUT_BYTES).then(|| bytes.to_vec());
    }
    let pixels = surface.decode_rgba32f(MAX_DECODE_OUTPUT_BYTES).ok()?;
    Some(
        pixels
            .into_iter()
            .flat_map(|value| f16::from_f32(value).to_le_bytes())
            .collect(),
    )
}
