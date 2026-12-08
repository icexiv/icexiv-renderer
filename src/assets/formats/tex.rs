//! Texture decoding and hardware BC passthrough adapter built on `icexiv_data::tex`.
use crate::assets::model::{ModelTextureBc, ModelTextureBcFormat, ModelTextureBcMip, ModelTextureKind};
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

pub struct DecodedModelTexture {
    pub width: u16,
    pub height: u16,
    pub array_size: u16,
    pub array_layer_height: u16,
    pub rgba: Vec<u8>,
    pub bc: Option<ModelTextureBc>,
    pub cube_mips: Vec<Vec<u8>>,
}

/// Preserve authored cube levels for environment samplers. Index maps require CPU pixels;
/// other 2D BC images can retain their compressed 4×4-aligned mip levels.
pub fn decode_tex_bytes_for_model(
    bytes: &[u8],
    kind: ModelTextureKind,
) -> Option<DecodedModelTexture> {
    let tex = Tex::parse(bytes).ok()?;
    if tex.layout() == Layout::Cube {
        if kind != ModelTextureKind::Environment {
            return None;
        }
        let mut budget = MAX_DECODE_OUTPUT_BYTES;
        let mut cube_mips = Vec::with_capacity(tex.mip_count());
        for mip in tex.mips() {
            let mut level = mip.decode_rgba8(budget).ok()?;
            budget = budget.checked_sub(level.len())?;
            apply_single_channel_rgba_convention(tex.format(), &mut level);
            cube_mips.push(level);
        }
        return Some(DecodedModelTexture {
            width: tex.width(),
            height: tex.height(),
            array_size: 6,
            array_layer_height: tex.height(),
            rgba: Vec::new(),
            bc: None,
            cube_mips,
        });
    }
    if kind != ModelTextureKind::Index && tex.layout() == Layout::D2 {
        let bc_format = match tex.format() {
            Format::Bc1 => Some(ModelTextureBcFormat::Bc1),
            Format::Bc2 => Some(ModelTextureBcFormat::Bc2),
            Format::Bc3 => Some(ModelTextureBcFormat::Bc3),
            Format::Bc5 => Some(ModelTextureBcFormat::Bc5),
            Format::Bc7 => Some(ModelTextureBcFormat::Bc7),
            _ => None,
        };
        if let Some(format) = bc_format
            && tex.width() >= 4
            && tex.height() >= 4
            && tex.width() % 4 == 0
            && tex.height() % 4 == 0
        {
            let mut mips = Vec::with_capacity(tex.mip_count());
            for mip in tex.mips() {
                if mip.width() < 4 || mip.height() < 4 || mip.width() % 4 != 0 || mip.height() % 4 != 0 {
                    break;
                }
                mips.push(ModelTextureBcMip {
                    width: mip.width(),
                    height: mip.height(),
                    data: mip.data().to_vec(),
                });
            }
            if !mips.is_empty() {
                return Some(DecodedModelTexture {
                    width: tex.width(),
                    height: tex.height(),
                    array_size: 1,
                    array_layer_height: tex.height(),
                    rgba: Vec::new(),
                    cube_mips: Vec::new(),
                    bc: Some(ModelTextureBc { format, mips }),
                });
            }
        }
    }

    let decoded = decode_tex_bytes_rgba_with_layout(bytes)?;
    Some(DecodedModelTexture {
        width: decoded.width,
        height: decoded.height,
        array_size: decoded.array_size,
        array_layer_height: decoded.array_layer_height,
        rgba: decoded.rgba,
        bc: None,
        cube_mips: Vec::new(),
    })
}

/// Lazily decode mip 0 of a hardware BC payload into RGBA8 (fallback for GPUs without
/// `TEXTURE_COMPRESSION_BC` or CPU pixel inspection).
pub fn decode_bc_base_to_rgba(bc: &ModelTextureBc) -> Option<Vec<u8>> {
    let base = bc.mips.first()?;
    decode_tex_slice_rgba_raw(
        bc.format.raw_tex_format_id(),
        &base.data,
        usize::from(base.width),
        usize::from(base.height),
        1,
    )
}

/// Fast alpha presence check (< 250) on a BC-compressed base mip without decoding RGB pixels.
pub fn bc_has_alpha(bc: &ModelTextureBc) -> bool {
    let Some(base) = bc.mips.first() else {
        return false;
    };
    match bc.format {
        ModelTextureBcFormat::Bc5 => false,
        ModelTextureBcFormat::Bc1 => {
            for block in base.data.chunks_exact(8) {
                let c0 = u16::from_le_bytes([block[0], block[1]]);
                let c1 = u16::from_le_bytes([block[2], block[3]]);
                if c0 <= c1 {
                    let indices = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);
                    for i in 0..16 {
                        if ((indices >> (i * 2)) & 0b11) == 0b11 {
                            return true;
                        }
                    }
                }
            }
            false
        }
        ModelTextureBcFormat::Bc2 => {
            for block in base.data.chunks_exact(16) {
                if block[..8].iter().any(|&b| b != 0xFF) {
                    return true;
                }
            }
            false
        }
        ModelTextureBcFormat::Bc3 => {
            for block in base.data.chunks_exact(16) {
                let a0 = block[0];
                let a1 = block[1];
                if a0 == 255 && a1 == 255 {
                    continue;
                }
                if a0 < 250 && a1 < 250 {
                    return true;
                }
                // Decode the 48-bit 3-bit alpha index table for this block.
                let mut table = [0u8; 8];
                table[0] = a0;
                table[1] = a1;
                if a0 > a1 {
                    for i in 1..7u16 {
                        table[i as usize + 1] =
                            (((7 - i) * u16::from(a0) + i * u16::from(a1)) / 7) as u8;
                    }
                } else {
                    for i in 1..5u16 {
                        table[i as usize + 1] =
                            (((5 - i) * u16::from(a0) + i * u16::from(a1)) / 5) as u8;
                    }
                    table[6] = 0;
                    table[7] = 255;
                }
                let bits = u64::from_le_bytes([
                    block[2], block[3], block[4], block[5], block[6], block[7], 0, 0,
                ]);
                for i in 0..16 {
                    let idx = ((bits >> (i * 3)) & 0b111) as usize;
                    if table[idx] < 250 {
                        return true;
                    }
                }
            }
            false
        }
        ModelTextureBcFormat::Bc7 => {
            for block in base.data.chunks_exact(16) {
                let mode = block[0].trailing_zeros();
                // Modes 0..=3 encode RGB only (alpha is always 255).
                if mode <= 3 || mode >= 8 {
                    continue;
                }
                if mode == 6 {
                    // Mode 6: bits 0..7=mode, 7..49=RGB, 49..63=A0(7)/A1(7), 63..65=P0/P1.
                    let lo = u64::from_le_bytes(block[0..8].try_into().unwrap());
                    let hi = u64::from_le_bytes(block[8..16].try_into().unwrap());
                    let a0 = (((lo >> 49) & 0x7F) << 1) | ((lo >> 63) & 1);
                    let a1 = (((lo >> 56) & 0x7F) << 1) | (hi & 1);
                    if a0 >= 250 && a1 >= 250 {
                        continue;
                    }
                    if a0 < 250 && a1 < 250 {
                        return true;
                    }
                }
                // Rare alpha-capable block (mode 4/5/7 or mixed mode 6): decode just this 4x4 block.
                if let Some(rgba) = decode_tex_slice_rgba_raw(0x6432, block, 4, 4, 1)
                    && rgba.chunks_exact(4).any(|px| px[3] < 250)
                {
                    return true;
                }
            }
            false
        }
    }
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

    fn d2_fixture(format: u32, width: u16, height: u16, mips: &[&[u8]]) -> Vec<u8> {
        let mut bytes = vec![0_u8; 80];
        bytes[0..4].copy_from_slice(&TYPE_2D.to_le_bytes());
        bytes[4..8].copy_from_slice(&format.to_le_bytes());
        bytes[8..10].copy_from_slice(&width.to_le_bytes());
        bytes[10..12].copy_from_slice(&height.to_le_bytes());
        bytes[12..14].copy_from_slice(&1_u16.to_le_bytes());
        bytes[14] = mips.len() as u8;
        let mut offset = 80u32;
        for (i, mip) in mips.iter().enumerate() {
            bytes[28 + i * 4..32 + i * 4].copy_from_slice(&offset.to_le_bytes());
            offset += mip.len() as u32;
        }
        for mip in mips {
            bytes.extend_from_slice(mip);
        }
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
        block[0] = 0x80;
        block[1] = 0xF0;
        block[8..10].copy_from_slice(&0xF800_u16.to_le_bytes());
        block[10..12].copy_from_slice(&0x001F_u16.to_le_bytes());
        block[12] = 0b00_01_00_00;
        let rgba = decode_tex_slice_rgba_raw(0x3430, &block, 4, 4, 1).expect("decoded bc2");
        assert_eq!(&rgba[0..4], &[255, 0, 0, 0]);
        assert_eq!(&rgba[4..8], &[255, 0, 0, 136]);
        assert_eq!(&rgba[8..12], &[0, 0, 255, 0]);
        assert_eq!(&rgba[12..16], &[255, 0, 0, 255]);
    }

    #[test]
    fn bc2_crops_partial_edge_blocks() {
        let mut block = [0_u8; 16];
        block[0..8].fill(0xFF);
        block[8..10].copy_from_slice(&0x07E0_u16.to_le_bytes());
        block[10..12].copy_from_slice(&0x07E0_u16.to_le_bytes());
        let rgba = decode_tex_slice_rgba_raw(0x3430, &block, 2, 2, 1).expect("decoded bc2");
        assert_eq!(rgba.len(), 2 * 2 * 4);
        assert_eq!(&rgba[0..4], &[0, 255, 0, 255]);
        assert_eq!(&rgba[12..16], &[0, 255, 0, 255]);
    }

    #[test]
    fn bc2_rejects_short_data() {
        assert!(decode_tex_slice_rgba_raw(0x3430, &[0; 15], 4, 4, 1).is_none());
    }

    #[test]
    fn bc_passthrough_retains_4x4_aligned_mips_and_detects_alpha() {
        // 8x8 BC1 with 3 mips (8x8, 4x4, 2x2): passthrough keeps 8x8 and 4x4, stops before 2x2.
        let mut mip0 = vec![0u8; 4 * 8];
        // Opaque BC1 block (c0 > c1)
        for blk in mip0.chunks_exact_mut(8) {
            blk[0..2].copy_from_slice(&0xF800u16.to_le_bytes());
            blk[2..4].copy_from_slice(&0x001Fu16.to_le_bytes());
        }
        let mip1 = [0x00, 0xF8, 0x1F, 0x00, 0, 0, 0, 0];
        let mip2 = [0x00, 0xF8, 0x1F, 0x00, 0, 0, 0, 0];
        let bytes = d2_fixture(0x3420, 8, 8, &[&mip0, &mip1, &mip2]);

        let model_tex = decode_tex_bytes_for_model(&bytes, ModelTextureKind::BaseColor).unwrap();
        assert!(model_tex.rgba.is_empty());
        let bc = model_tex.bc.as_ref().expect("BC1 passthrough");
        assert_eq!(bc.format, ModelTextureBcFormat::Bc1);
        assert_eq!(bc.mips.len(), 2);
        assert_eq!((bc.mips[0].width, bc.mips[0].height), (8, 8));
        assert_eq!((bc.mips[1].width, bc.mips[1].height), (4, 4));
        assert!(!bc_has_alpha(bc));

        // Lazy fallback decodes to expected red pixels.
        let decoded = decode_bc_base_to_rgba(bc).unwrap();
        assert_eq!(decoded.len(), 8 * 8 * 4);
        assert_eq!(&decoded[0..4], &[255, 0, 0, 255]);

        // Transparent BC1 block (c0 <= c1 and index 3 present)
        let mut alpha_bc = bc.clone();
        alpha_bc.mips[0].data[0..2].copy_from_slice(&0x0000u16.to_le_bytes());
        alpha_bc.mips[0].data[2..4].copy_from_slice(&0xFFFFu16.to_le_bytes());
        alpha_bc.mips[0].data[4] = 0b11;
        assert!(bc_has_alpha(&alpha_bc));

        // BC7 mode 6 with A0=127, A1=127, P0=1, P1=1 is opaque
        let mut bc7_opaque = [0u8; 16];
        let lo = (1u64 << 6) | (0x7FFFu64 << 49);
        let hi = 1u64;
        bc7_opaque[0..8].copy_from_slice(&lo.to_le_bytes());
        bc7_opaque[8..16].copy_from_slice(&hi.to_le_bytes());
        assert!(!bc_has_alpha(&ModelTextureBc {
            format: ModelTextureBcFormat::Bc7,
            mips: vec![ModelTextureBcMip {
                width: 4,
                height: 4,
                data: bc7_opaque.to_vec(),
            }],
        }));

        // BC7 mode 6 with A0=0, A1=0 is transparent
        let mut bc7_alpha = [0u8; 16];
        bc7_alpha[0] = 1u8 << 6;
        assert!(bc_has_alpha(&ModelTextureBc {
            format: ModelTextureBcFormat::Bc7,
            mips: vec![ModelTextureBcMip {
                width: 4,
                height: 4,
                data: bc7_alpha.to_vec(),
            }],
        }));
    }
}
