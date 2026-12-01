//! Texture decoding adapter built on `icexiv_data::tex`.
use icexiv_data::tex::{Format, Header, Layout, Tex};

const MAX_DECODE_OUTPUT_BYTES: usize = 256 * 1024 * 1024;
const TYPE_2D: u32 = 0x0080_0000;

pub struct DecodedTextureRgba {
    pub width: u16,
    pub height: u16,
    pub array_size: u16,
    pub array_layer_height: u16,
    pub rgba: Vec<u8>,
}

/// Decode mip 0 of raw FFXIV `.tex` bytes via `icexiv_data::tex::Tex`.
/// Preserves the renderer's stacked 2D-array layout and grayscale alpha convention
/// for single-channel `A8` / `BC4` textures.
pub fn decode_tex_bytes_rgba_with_layout(bytes: &[u8]) -> Option<DecodedTextureRgba> {
    let tex = Tex::parse(bytes).ok()?;
    let mip = tex.mip(0).ok()?;
    let width = mip.width();
    let array_layer_height = mip.height();
    let array_size: u16 = match tex.layout() {
        Layout::D2Array => u16::from(tex.raw_array_size()),
        _ => 1,
    };
    let mut rgba = mip.decode_rgba8(MAX_DECODE_OUTPUT_BYTES).ok()?;
    apply_single_channel_rgba_convention(tex.format(), &mut rgba);

    let height = array_layer_height.checked_mul(array_size)?;
    let expected_len = usize::from(width)
        .checked_mul(usize::from(height))?
        .checked_mul(4)?;
    if rgba.len() != expected_len {
        return None;
    }

    Some(DecodedTextureRgba {
        width,
        height,
        array_size,
        array_layer_height,
        rgba,
    })
}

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

/// Decode a single 2D mip/face slice with raw FFXIV format ID via `icexiv_data::tex`.
pub fn decode_tex_slice_rgba_raw(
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
    apply_single_channel_rgba_convention(header.format(), &mut rgba);
    Some(rgba)
}

/// Decode a single 2D float/HDR slice (e.g. BC6H_SF16 or R16G16B16A16F) to RGBA32F via `icexiv_data::tex`.
pub fn decode_tex_slice_rgba32f_raw(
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

fn apply_single_channel_rgba_convention(format: Format, rgba: &mut [u8]) {
    match format {
        // 单通道 A8（VFX 光点贴图常见）：灰度复制到四通道。
        Format::A8 => {
            for px in rgba.chunks_exact_mut(4) {
                let v = px[3];
                px[0] = v;
                px[1] = v;
                px[2] = v;
            }
        }
        // 面妆 decal 等单通道贴图：BC4 灰度复制到 RGBA 四通道（形状同时进 rgb 与 alpha）。
        Format::Bc4 => {
            for px in rgba.chunks_exact_mut(4) {
                px[3] = px[0];
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXTURE_TYPE_2D_ARRAY: u32 = 0x1000_0000;

    fn array_fixture(format: u32, width: u16, height: u16, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0_u8; 80];
        bytes[0..4].copy_from_slice(&TEXTURE_TYPE_2D_ARRAY.to_le_bytes());
        bytes[4..8].copy_from_slice(&format.to_le_bytes());
        bytes[8..10].copy_from_slice(&width.to_le_bytes());
        bytes[10..12].copy_from_slice(&height.to_le_bytes());
        bytes[12..14].copy_from_slice(&1_u16.to_le_bytes());
        bytes[14] = 1;
        bytes[15] = 2;
        bytes[28..32].copy_from_slice(&80_u32.to_le_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn bgra_array_layers_decode_distinctly() {
        let bytes = array_fixture(0x1450, 1, 1, &[0, 0, 255, 255, 255, 0, 0, 255]);
        let decoded = decode_tex_bytes_rgba_with_layout(&bytes).unwrap();
        assert_eq!(
            (
                decoded.width,
                decoded.height,
                decoded.array_size,
                decoded.array_layer_height
            ),
            (1, 2, 2, 1)
        );
        assert_eq!(decoded.rgba, [255, 0, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn bc1_array_small_layers_round_blocks_separately() {
        let mut data = vec![0_u8; 16];
        data[0..2].copy_from_slice(&0xf800_u16.to_le_bytes());
        data[8..10].copy_from_slice(&0x001f_u16.to_le_bytes());
        let bytes = array_fixture(0x3420, 2, 2, &data);
        let decoded = decode_tex_bytes_rgba_with_layout(&bytes).unwrap();
        assert_eq!(decoded.rgba.len(), 32);
        assert_eq!(&decoded.rgba[..4], &[255, 0, 0, 255]);
        assert_eq!(&decoded.rgba[16..20], &[0, 0, 255, 255]);
    }

    #[test]
    fn truncated_array_returns_none() {
        let bytes = array_fixture(0x1450, 1, 1, &[0, 0, 255, 255]);
        assert!(decode_tex_bytes_rgba_with_layout(&bytes).is_none());
    }

    #[test]
    fn bc4_replicates_grayscale_into_alpha() {
        let mut block = [0_u8; 8];
        block[0] = 200;
        block[1] = 100;
        let rgba = decode_tex_slice_rgba_raw(0x6120, &block, 4, 4, 1).expect("decoded bc4");
        assert_eq!(&rgba[0..4], &[200, 200, 200, 200]);
    }

    #[test]
    fn a8_replicates_alpha_into_rgb() {
        let rgba = decode_tex_slice_rgba_raw(0x1131, &[42, 180], 2, 1, 1).expect("decoded a8");
        assert_eq!(rgba, [42, 42, 42, 42, 180, 180, 180, 180]);
    }

    #[test]
    fn bc2_decodes_explicit_alpha_and_rgb565_color() {
        let mut block = [0_u8; 16];
        for index in 0..16 {
            let alpha = index as u8;
            if index % 2 == 0 {
                block[index / 2] |= alpha;
            } else {
                block[index / 2] |= alpha << 4;
            }
        }
        block[8..10].copy_from_slice(&0xf800_u16.to_le_bytes());
        block[10..12].copy_from_slice(&0x07e0_u16.to_le_bytes());

        let rgba = decode_tex_slice_rgba_raw(0x3430, &block, 4, 4, 1).expect("decoded bc2");
        assert_eq!(&rgba[0..4], &[255, 0, 0, 0]);
        assert_eq!(&rgba[4..8], &[255, 0, 0, 17]);
        assert_eq!(&rgba[60..64], &[255, 0, 0, 255]);
    }

    #[test]
    fn bc2_crops_partial_edge_blocks() {
        let mut block = [0_u8; 16];
        block[0..8].fill(0xff);
        block[8..10].copy_from_slice(&0x001f_u16.to_le_bytes());

        let rgba = decode_tex_slice_rgba_raw(0x3430, &block, 2, 2, 1).expect("decoded bc2");
        assert_eq!(rgba.len(), 16);
        assert_eq!(&rgba[0..4], &[0, 0, 255, 255]);
        assert_eq!(&rgba[12..16], &[0, 0, 255, 255]);
    }

    #[test]
    fn bc2_rejects_short_data() {
        assert!(decode_tex_slice_rgba_raw(0x3430, &[0; 15], 4, 4, 1).is_none());
    }
}
