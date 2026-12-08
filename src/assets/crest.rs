//! Free company heraldry from retail UI textures, composed once per appearance.
use super::Resource;
use super::formats::tex::{DecodedTextureRgba, decode_tex_bytes_rgba_with_layout};
use super::model::{ModelAsset, ModelTexture, ModelTextureKind};
use anyhow::{Context, Result, ensure};

/// Icon IDs select the escutcheon (e.g. 90433) and the already coloured charge
/// (e.g. 92037). The ordinary selects one of 64 tiles in CrestBase.tex.
/// Colours are sRGB bytes, matching the UI textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompanyCrest {
    pub frame_icon: u32,
    pub charge_icon: u32,
    pub ordinary: u8,
    pub field_color: [u8; 3],
    pub ordinary_color: [u8; 3],
    pub border_color: [u8; 3],
}

impl CompanyCrest {
    /// The left texel of each of the first sixteen palette rows is one UI tincture.
    pub fn tinctures(source: &mut impl Resource) -> Result<[[u8; 3]; 16]> {
        let bytes = source.read("ui/crest/crestpalette.tex")?;
        let image = decode_tex_bytes_rgba_with_layout(&bytes).context("decoding crest palette")?;
        ensure!(
            image.width == 16 && image.height == 256,
            "invalid crest palette"
        );
        Ok(std::array::from_fn(|i| {
            let offset = i * usize::from(image.width) * 4;
            [
                image.rgba[offset],
                image.rgba[offset + 1],
                image.rgba[offset + 2],
            ]
        }))
    }

    pub fn compose(&self, source: &mut impl Resource) -> Result<ModelTexture> {
        let icon = |id: u32| format!("ui/icon/{:03}000/{id:06}.tex", id / 1000);
        let mut read = |path: &str| -> Result<DecodedTextureRgba> {
            let bytes = source
                .read(path)
                .with_context(|| format!("loading {path}"))?;
            decode_tex_bytes_rgba_with_layout(&bytes).with_context(|| format!("decoding {path}"))
        };
        ensure!(self.ordinary < 64, "ordinary index must be below 64");
        let frame = read(&icon(self.frame_icon))?;
        let charge = read(&icon(self.charge_icon))?;
        let atlas = read("ui/crest/crestbase.tex")?;
        ensure!(
            atlas.width >= 8 && atlas.height >= 8 && atlas.width % 8 == 0 && atlas.height % 8 == 0,
            "invalid crest pattern atlas"
        );
        let (w, h) = (usize::from(frame.width), usize::from(frame.height));
        let (cw, ch) = (usize::from(charge.width), usize::from(charge.height));
        let aw = usize::from(atlas.width);
        let (tw, th) = (aw / 8, usize::from(atlas.height) / 8);
        let t = usize::from(self.ordinary);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let pattern =
                    atlas.rgba[4 * ((t / 8 * th + y * th / h) * aw + t % 8 * tw + x * tw / w)];
                let pos = 4 * (y * w + x);
                let symbol = 4 * ((y * ch / h) * cw + x * cw / w);
                let frame_pixel = &frame.rgba[pos..pos + 4];
                let symbol_pixel = &charge.rgba[symbol..symbol + 4];
                rgba.extend(self.pixel(pattern, frame_pixel, symbol_pixel));
            }
        }
        Ok(ModelTexture {
            path: "runtime/company-crest".into(),
            kind: ModelTextureKind::BaseColor,
            width: frame.width,
            height: frame.height,
            rgba,
            array_size: 1,
            array_layer_height: frame.height,
            texel_layout: Default::default(),
            bc: None,
            rgba_f32: None,
            cube_mips: Vec::new(),
        })
    }

    fn pixel(&self, pattern: u8, frame: &[u8], charge: &[u8]) -> [u8; 4] {
        let mix = |a: u8, b: u8, t: u8| {
            ((u32::from(a) * u32::from(255 - t) + u32::from(b) * u32::from(t) + 127) / 255) as u8
        };
        let mut out = [0; 4];
        for i in 0..3 {
            let field = mix(self.field_color[i], self.ordinary_color[i], pattern);
            let decorated = mix(field, charge[i], charge[3]);
            out[i] = mix(self.border_color[i], decorated, frame[0]);
        }
        out[3] = frame[3];
        out
    }
}

impl ModelAsset {
    /// Replace or clear the crest on housing signs and the explicitly enabled
    /// equipment material slots in this model. Reuse the previous texture entry.
    pub fn set_company_crest(&mut self, crest: Option<ModelTexture>, equipment_slots: &[usize]) {
        let previous = self
            .textures
            .iter()
            .position(|t| t.path == "runtime/company-crest");
        if crest.is_none() && previous.is_some_and(|i| i + 1 == self.textures.len()) {
            self.textures.pop();
        }
        let index = crest.map(|mut texture| {
            texture.path = "runtime/company-crest".into();
            if let Some(index) = previous {
                self.textures[index] = texture;
                index
            } else {
                self.textures.push(texture);
                self.textures.len() - 1
            }
        });
        for (slot, material) in self.materials.iter_mut().enumerate() {
            let housing = material.shader_package_name.as_deref() == Some("bgcrestchange.shpk");
            material.crest_texture = index.filter(|_| housing || equipment_slots.contains(&slot));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_charge_and_border_use_independent_masks() {
        let crest = CompanyCrest {
            frame_icon: 90433,
            charge_icon: 92037,
            ordinary: 4,
            field_color: [10, 20, 30],
            ordinary_color: [210, 120, 30],
            border_color: [4, 5, 6],
        };
        let empty = [0; 4];
        assert_eq!(crest.pixel(0, &[255; 4], &empty), [10, 20, 30, 255]);
        assert_eq!(crest.pixel(128, &[255; 4], &empty), [110, 70, 30, 255]);
        assert_eq!(crest.pixel(255, &[255; 4], &[1, 2, 3, 255]), [1, 2, 3, 255]);
        assert_eq!(crest.pixel(0, &[0, 0, 0, 80], &[255; 4]), [4, 5, 6, 80]);
        assert_eq!(crest.pixel(100, &[255, 255, 255, 0], &[255; 4])[3], 0);
    }
}
