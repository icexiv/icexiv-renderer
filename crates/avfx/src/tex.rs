//! Minimal `icexiv_data::tex` slice decoder for `.atex` textures referenced by AVFX.
use icexiv_data::tex::{Format, Header};

const MAX_DECODE_OUTPUT_BYTES: usize = 256 * 1024 * 1024;
const TYPE_2D: u32 = 0x0080_0000;

fn parse_single_2d_header(format: u32, width: usize, height: usize) -> Option<Header> {
    let w = u16::try_from(width).ok()?;
    let h = u16::try_from(height).ok()?;
    let mut header_bytes = [0_u8; 80];
    header_bytes[0..4].copy_from_slice(&TYPE_2D.to_le_bytes());
    header_bytes[4..8].copy_from_slice(&format.to_le_bytes());
    header_bytes[8..10].copy_from_slice(&w.to_le_bytes());
    header_bytes[10..12].copy_from_slice(&h.to_le_bytes());
    header_bytes[12..14].copy_from_slice(&1_u16.to_le_bytes());
    header_bytes[14] = 1;
    header_bytes[15] = 0;
    header_bytes[28..32].copy_from_slice(&80_u32.to_le_bytes());
    Header::parse(&header_bytes).ok()
}

pub(crate) fn decode_tex_slice_rgba_raw(
    format: u32,
    data: &[u8],
    width: usize,
    height: usize,
    depth: usize,
) -> Option<Vec<u8>> {
    let stacked_height = height.checked_mul(depth.max(1))?;
    let header = parse_single_2d_header(format, width, stacked_height)?;
    let range = header.mip_range(0).ok()?;
    let slice_len = range.end.checked_sub(range.start)?;
    let slice = data.get(..slice_len)?;
    let mip = header.mip(0, slice).ok()?;
    let mut rgba = mip.decode_rgba8(MAX_DECODE_OUTPUT_BYTES).ok()?;
    match header.format() {
        Format::A8 => {
            for px in rgba.chunks_exact_mut(4) {
                let v = px[3];
                px[0] = v;
                px[1] = v;
                px[2] = v;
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

pub(crate) fn decode_tex_slice_rgba32f_raw(
    format: u32,
    data: &[u8],
    width: usize,
    height: usize,
) -> Option<Vec<f32>> {
    let header = parse_single_2d_header(format, width, height)?;
    let range = header.mip_range(0).ok()?;
    let slice_len = range.end.checked_sub(range.start)?;
    let slice = data.get(..slice_len)?;
    let mip = header.mip(0, slice).ok()?;
    mip.decode_rgba32f(MAX_DECODE_OUTPUT_BYTES).ok()
}
