//! Retail `ENVB` Track 9 (`ToneMapLut`) and Track 10 (`ColorFilter` / `ColorFilter_DarkBlend`)
//! decoding, matrix composition, and 1D LUT generation.
//!
//! All offsets, constants, matrix products, and curve equations match `ffxiv_dx11.exe`
//! (`66ee0–671d8`, `67826–67a50`, `826c0–82898`, `3456c0–345b96`, `366072–366183`,
//! `36d040–36d787`) and `050000` DXBC (`tonemaplut.0`, `tonemapping.0`,
//! `colorfilter.0`, `colorfilter_darkblend.0`).

use anyhow::{Context, Result, ensure};
use glam::Vec3;
use icexiv_data::envb;

/// Width of the retail 1D tone-map lookup table (`ToneMapLut.shcd`, `0x400 x 1`).
pub const TONE_MAP_LUT_WIDTH: usize = 1024;
/// Width of the retail CPU-generated 1D color filter curve (`ColorFilter.shcd`, `256 x 1`).
pub const COLOR_FILTER_LUT_WIDTH: usize = 256;
/// Dawntrail 7.0 Track 10 dark-blend extension magic (`0x56373030` = `"007V"`).
const TRACK10_V700_MAGIC: [u8; 4] = *b"007V";
/// Default tone-map HDR upper range (`Post+466c` = `4.0`).
pub const DEFAULT_TONE_MAP_RANGE: f32 = 4.0;
/// Neutral middle-grey target (`Post+4660` = `0.18`).
pub const DEFAULT_TONE_MAP_EXPOSURE: f32 = 0.18;

/// Sampled `ENVB` Track 9 tone-mapping parameters after client CPU transforms
/// (`adaptation_rate' = 10^(rate - 1.0)`, `exposure' = exposure^2`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherToneMap {
    /// `10^(raw_adaptation_rate - 1.0)`, static constructor default `1.0`.
    pub adaptation_rate: f32,
    /// `raw_exposure^2`, static constructor default `0.18`.
    pub exposure: f32,
    /// `cAdaptLumParam.x`, static default `0.0`.
    pub min_exposure: f32,
    /// `cAdaptLumParam.y`, static default `10.0`.
    pub max_exposure: f32,
    /// `cToneMapParam[0].y` (linear exposure vs shoulder curve), default `1.0`.
    pub curve_blend: f32,
    /// `cToneMapParam[0].x` (overall tone-map blend weight), default `1.0`.
    pub tone_blend: f32,
    /// `Post+466c` upper luminance range `R`, default `4.0`.
    pub range: f32,
}

impl Default for WeatherToneMap {
    fn default() -> Self {
        Self {
            adaptation_rate: 1.0,
            exposure: DEFAULT_TONE_MAP_EXPOSURE,
            min_exposure: 0.0,
            max_exposure: 10.0,
            curve_blend: 1.0,
            tone_blend: 1.0,
            range: DEFAULT_TONE_MAP_RANGE,
        }
    }
}

impl WeatherToneMap {
    /// Interpolate two raw Track 9 keys and apply client CPU transforms (`67846–67893`).
    pub fn from_track9_keys(a: envb::ToneMapping, b: envb::ToneMapping, w: f32) -> Self {
        let lerp = |x: f32, y: f32| x * (1.0 - w) + y * w;
        let raw_rate = lerp(a.adaptation_rate, b.adaptation_rate);
        let raw_exp = lerp(a.adapted_luminance_wxy[0], b.adapted_luminance_wxy[0]);
        let min_exposure = lerp(a.adapted_luminance_wxy[1], b.adapted_luminance_wxy[1]).max(0.0);
        let max_exposure =
            lerp(a.adapted_luminance_wxy[2], b.adapted_luminance_wxy[2]).max(min_exposure);
        let curve_blend = lerp(a.tone_map_yx[0], b.tone_map_yx[0]).clamp(0.0, 1.0);
        let tone_blend = lerp(a.tone_map_yx[1], b.tone_map_yx[1]).clamp(0.0, 1.0);
        Self {
            adaptation_rate: 10.0_f32.powf((raw_rate - 1.0).clamp(-6.0, 6.0)),
            exposure: raw_exp * raw_exp,
            min_exposure,
            max_exposure,
            curve_blend,
            tone_blend,
            range: DEFAULT_TONE_MAP_RANGE,
        }
    }

    pub fn blend(a: Option<Self>, b: Option<Self>, w: f32) -> Option<Self> {
        let a = a.unwrap_or_default();
        let b = b.unwrap_or_default();
        let lerp = |x: f32, y: f32| x * (1.0 - w) + y * w;
        Some(Self {
            adaptation_rate: lerp(a.adaptation_rate, b.adaptation_rate),
            exposure: lerp(a.exposure, b.exposure),
            min_exposure: lerp(a.min_exposure, b.min_exposure),
            max_exposure: lerp(a.max_exposure, b.max_exposure),
            curve_blend: lerp(a.curve_blend, b.curve_blend),
            tone_blend: lerp(a.tone_blend, b.tone_blend),
            range: lerp(a.range, b.range),
        })
    }

    /// Resolve effective adapted luminance scalar `a` (`sAdaptedLum.r`).
    pub fn effective_adapted_luminance(&self, adapted_override: Option<f32>) -> f32 {
        let raw = adapted_override.unwrap_or_else(|| self.exposure / DEFAULT_TONE_MAP_EXPOSURE);
        let lo = self.min_exposure.max(0.001);
        let hi = self.max_exposure.max(lo);
        if adapted_override.is_some() {
            raw.max(0.001)
        } else {
            raw.clamp(lo, hi)
        }
    }

    /// Returns true when the resolved `ToneMapLut` matches the Studio analytic formula
    /// (`a == 1.0`, `range == 4.0`, `curve_blend == 1.0`, `tone_blend == 1.0`).
    pub fn is_studio_default(&self, adapted_override: Option<f32>) -> bool {
        let a = self.effective_adapted_luminance(adapted_override);
        (a - 1.0).abs() <= 1e-4
            && (self.range - DEFAULT_TONE_MAP_RANGE).abs() <= 1e-4
            && (self.curve_blend - 1.0).abs() <= 1e-4
            && (self.tone_blend - 1.0).abs() <= 1e-4
    }

    /// Evaluate the exact retail `1024 x 1` `ToneMapLut.shcd` table (`366072–366183`, `tonemaplut.0`).
    ///
    /// For each texel `i in 0..1024`:
    /// - `x = max(R * i / 1023.0, 0.001)`
    /// - `y = max(1.0 - x / R, 0.0)`
    /// - `q = max(1.0 - y^(a * R), 0.001 * a) / x`
    /// - `LUT[i] = mix(1.0, mix(a, q, curve_blend), tone_blend)`
    pub fn build_lut(&self, adapted_override: Option<f32>) -> [f32; TONE_MAP_LUT_WIDTH] {
        let r = self.range.max(0.001);
        let a = self.effective_adapted_luminance(adapted_override);
        let cb = self.curve_blend.clamp(0.0, 1.0);
        let tb = self.tone_blend.clamp(0.0, 1.0);
        let mut lut = [1.0f32; TONE_MAP_LUT_WIDTH];
        let denom = (TONE_MAP_LUT_WIDTH - 1) as f32;
        for (i, slot) in lut.iter_mut().enumerate() {
            let x = (r * (i as f32) / denom).max(0.001);
            let y = (1.0 - x / r).max(0.0);
            let q = (1.0 - y.powf(a * r)).max(0.001 * a) / x;
            let curved = a * (1.0 - cb) + q * cb;
            *slot = 1.0 * (1.0 - tb) + curved * tb;
        }
        lut
    }
}

/// Decoded single keyframe of `ENVB` Track 10 (52 B base + optional Dawntrail `"007V"` 92 B record).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EnvbColorFilterKey {
    pub seconds: f32,
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub colorize_rgb: Vec3,
    pub colorize_weight: f32,
    pub sepia: f32,
    pub monochrome: f32,
    pub invert: f32,
    pub levels_min: f32,
    pub levels_max: f32,
    pub use_curve_bc: bool,
    pub has_dark_blend: bool,
    pub dark_saturation: f32,
    pub dark_threshold: f32,
    pub dark_width: f32,
    pub dark_colorize_weight: f32,
    pub dark_colorize_rgb: Vec3,
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32> {
    let slice = bytes
        .get(at..at + 4)
        .with_context(|| format!("ENVB Track 10 out of bounds at {at:#x}"))?;
    Ok(u32::from_le_bytes(slice.try_into().unwrap()))
}

fn read_f32(bytes: &[u8], at: usize) -> Result<f32> {
    let v = f32::from_bits(read_u32(bytes, at)?);
    ensure!(v.is_finite(), "ENVB Track 10 non-finite float at {at:#x}");
    Ok(v)
}

fn read_rel_rgb(bytes: &[u8], base: usize, rel_bits: u32) -> Result<Vec3> {
    let rel = rel_bits as i32;
    if rel == 0 {
        return Ok(Vec3::ONE);
    }
    let at = base
        .checked_add_signed(rel as isize)
        .context("ENVB Track 10 relative color offset overflow")?;
    let raw = bytes
        .get(at..at + 8)
        .with_context(|| format!("ENVB Track 10 color out of bounds at {at:#x}"))?;
    Ok(Vec3::new(
        f32::from(raw[0]) / 255.0,
        f32::from(raw[1]) / 255.0,
        f32::from(raw[2]) / 255.0,
    ))
}

/// Parse key `index` from `ENVB` Track 10 (`826f0–82898`).
pub(crate) fn parse_track10_key(
    envb: &[u8],
    track: &envb::Track<'_>,
    index: usize,
) -> Result<(f32, EnvbColorFilterKey)> {
    ensure!(track.id == 10, "expected ENVB track 10, got {}", track.id);
    let at = track.key_offset(index)?;
    ensure!(
        at.checked_add(52).is_some_and(|end| end <= envb.len()),
        "truncated ENVB Track 10 base key at {at:#x}"
    );
    let seconds = read_f32(envb, at)?;
    let hue = read_f32(envb, at + 0x04)?;
    let saturation = read_f32(envb, at + 0x08)?;
    let brightness = read_f32(envb, at + 0x0c)?;
    let contrast = read_f32(envb, at + 0x10)?;
    let colorize_rgb = read_rel_rgb(envb, at, read_u32(envb, at + 0x14)?)?;
    let colorize_weight = read_f32(envb, at + 0x18)?;
    let sepia = read_f32(envb, at + 0x1c)?;
    let monochrome = read_f32(envb, at + 0x20)?;
    let invert = read_f32(envb, at + 0x24)?;
    let levels_min = read_f32(envb, at + 0x28)?;
    let levels_max = read_f32(envb, at + 0x2c)?;
    let use_curve_bc = read_u32(envb, at + 0x30)? != 0;

    let mut has_dark_blend = false;
    let mut dark_saturation = 0.0;
    let mut dark_threshold = 0.0;
    let mut dark_width = 0.0;
    let mut dark_colorize_weight = 0.0;
    let mut dark_colorize_rgb = Vec3::ONE;

    if envb.get(at + 0x34..at + 0x38) == Some(&TRACK10_V700_MAGIC)
        && at.checked_add(0x4c).is_some_and(|end| end <= envb.len())
    {
        has_dark_blend = true;
        dark_saturation = read_f32(envb, at + 0x38)?;
        dark_threshold = read_f32(envb, at + 0x3c)?;
        dark_width = read_f32(envb, at + 0x40)?;
        dark_colorize_weight = read_f32(envb, at + 0x44)?;
        dark_colorize_rgb = read_rel_rgb(envb, at, read_u32(envb, at + 0x48)?)?;
    }

    Ok((
        seconds,
        EnvbColorFilterKey {
            seconds,
            hue,
            saturation,
            brightness,
            contrast,
            colorize_rgb,
            colorize_weight,
            sepia,
            monochrome,
            invert,
            levels_min,
            levels_max,
            use_curve_bc,
            has_dark_blend,
            dark_saturation,
            dark_threshold,
            dark_width,
            dark_colorize_weight,
            dark_colorize_rgb,
        },
    ))
}

/// Sampled `ENVB` Track 10 color grading parameters for `ColorFilter` / `ColorFilter_DarkBlend`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherColorFilter {
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub colorize_rgb: Vec3,
    pub colorize_weight: f32,
    pub sepia: f32,
    pub monochrome: f32,
    pub invert: f32,
    pub levels_min: f32,
    pub levels_max: f32,
    pub use_curve_bc: bool,
    pub has_dark_blend: bool,
    pub dark_saturation: f32,
    pub dark_threshold: f32,
    pub dark_width: f32,
    pub dark_colorize_weight: f32,
    pub dark_colorize_rgb: Vec3,
}

impl Default for WeatherColorFilter {
    fn default() -> Self {
        Self {
            hue: 0.0,
            saturation: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            colorize_rgb: Vec3::ONE,
            colorize_weight: 0.0,
            sepia: 0.0,
            monochrome: 0.0,
            invert: 0.0,
            levels_min: 0.0,
            levels_max: 1.0,
            use_curve_bc: false,
            has_dark_blend: false,
            dark_saturation: 0.0,
            dark_threshold: 0.0,
            dark_width: 0.0,
            dark_colorize_weight: 0.0,
            dark_colorize_rgb: Vec3::ONE,
        }
    }
}

impl WeatherColorFilter {
    pub(crate) fn interpolate(a: EnvbColorFilterKey, b: EnvbColorFilterKey, w: f32) -> Self {
        let lerp = |x: f32, y: f32| x * (1.0 - w) + y * w;
        Self {
            hue: lerp(a.hue, b.hue),
            saturation: lerp(a.saturation, b.saturation),
            brightness: lerp(a.brightness, b.brightness),
            contrast: lerp(a.contrast, b.contrast),
            colorize_rgb: a.colorize_rgb.lerp(b.colorize_rgb, w),
            colorize_weight: lerp(a.colorize_weight, b.colorize_weight),
            sepia: lerp(a.sepia, b.sepia),
            monochrome: lerp(a.monochrome, b.monochrome),
            invert: lerp(a.invert, b.invert),
            levels_min: lerp(a.levels_min, b.levels_min),
            levels_max: lerp(a.levels_max, b.levels_max),
            use_curve_bc: if w < 0.5 {
                a.use_curve_bc
            } else {
                b.use_curve_bc
            },
            has_dark_blend: a.has_dark_blend || b.has_dark_blend,
            dark_saturation: lerp(a.dark_saturation, b.dark_saturation),
            dark_threshold: lerp(a.dark_threshold, b.dark_threshold),
            dark_width: lerp(a.dark_width, b.dark_width),
            dark_colorize_weight: lerp(a.dark_colorize_weight, b.dark_colorize_weight),
            dark_colorize_rgb: a.dark_colorize_rgb.lerp(b.dark_colorize_rgb, w),
        }
    }

    pub fn blend(a: Option<Self>, b: Option<Self>, w: f32) -> Option<Self> {
        if a.is_none() && b.is_none() {
            return None;
        }
        let a = a.unwrap_or_default();
        let b = b.unwrap_or_default();
        let lerp = |x: f32, y: f32| x * (1.0 - w) + y * w;
        Some(Self {
            hue: lerp(a.hue, b.hue),
            saturation: lerp(a.saturation, b.saturation),
            brightness: lerp(a.brightness, b.brightness),
            contrast: lerp(a.contrast, b.contrast),
            colorize_rgb: a.colorize_rgb.lerp(b.colorize_rgb, w),
            colorize_weight: lerp(a.colorize_weight, b.colorize_weight),
            sepia: lerp(a.sepia, b.sepia),
            monochrome: lerp(a.monochrome, b.monochrome),
            invert: lerp(a.invert, b.invert),
            levels_min: lerp(a.levels_min, b.levels_min),
            levels_max: lerp(a.levels_max, b.levels_max),
            use_curve_bc: if w < 0.5 {
                a.use_curve_bc
            } else {
                b.use_curve_bc
            },
            has_dark_blend: a.has_dark_blend || b.has_dark_blend,
            dark_saturation: lerp(a.dark_saturation, b.dark_saturation),
            dark_threshold: lerp(a.dark_threshold, b.dark_threshold),
            dark_width: lerp(a.dark_width, b.dark_width),
            dark_colorize_weight: lerp(a.dark_colorize_weight, b.dark_colorize_weight),
            dark_colorize_rgb: a.dark_colorize_rgb.lerp(b.dark_colorize_rgb, w),
        })
    }

    /// True when the dark-blend secondary matrix has a non-zero effect.
    pub fn dark_blend_active(&self) -> bool {
        const EPS: f32 = 1e-4;
        self.has_dark_blend
            && self.dark_threshold > EPS
            && (self.dark_saturation.abs() > EPS || self.dark_colorize_weight.abs() > EPS)
    }

    /// True when both the 256×1 curve and the affine color matrices are the identity transform.
    pub fn is_identity(&self) -> bool {
        const EPS: f32 = 1e-4;
        self.hue.abs() <= EPS
            && self.saturation.abs() <= EPS
            && self.brightness.abs() <= EPS
            && self.contrast.abs() <= EPS
            && self.colorize_weight.abs() <= EPS
            && self.sepia.abs() <= EPS
            && self.monochrome.abs() <= EPS
            && self.invert.abs() <= EPS
            && self.levels_min.abs() <= EPS
            && (self.levels_max - 1.0).abs() <= EPS
            && !self.dark_blend_active()
    }

    /// Compose the exact 8-matrix product `M_main` (`66ee0–6712b`) and return the 3 shader
    /// `dp4` rows for `cFilter[0..3]`.
    pub fn main_matrix_rows(&self) -> [[f32; 4]; 3] {
        let mut m = mat_hue(self.hue / 180.0);
        m = mat_mul(&m, &mat_saturation(self.saturation));
        if !self.use_curve_bc {
            m = mat_mul(&m, &mat_brightness(self.brightness));
            m = mat_mul(&m, &mat_contrast(self.contrast));
        }
        m = mat_mul(&m, &mat_colorize(self.colorize_rgb, self.colorize_weight));
        m = mat_mul(&m, &mat_sepia(self.sepia));
        m = mat_mul(&m, &mat_monochrome(self.monochrome));
        m = mat_mul(&m, &mat_invert(self.invert));
        to_shader_rows(&m)
    }

    /// Compose the exact Dawntrail dark-blend matrix `M_dark = M_dark_sat · M_dark_colorize`
    /// (`67160–671d8`) and return the 3 shader `dp4` rows for `cFilterForDark[0..3]`.
    pub fn dark_matrix_rows(&self) -> [[f32; 4]; 3] {
        let m = mat_mul(
            &mat_saturation(self.dark_saturation),
            &mat_colorize(self.dark_colorize_rgb, self.dark_colorize_weight),
        );
        to_shader_rows(&m)
    }

    /// Build the exact `256 x 1` CPU 1D curve LUT (`36d040–36d787`).
    pub fn build_curve_lut_u8(&self) -> [u8; COLOR_FILTER_LUT_WIDTH] {
        let mut lo = self.levels_min;
        let mut hi = self.levels_max;
        if hi - lo < 0.01 {
            let mid = 0.5 * (lo + hi);
            lo = mid - 0.005;
            hi = mid + 0.005;
        }
        let k = 0.5 / (hi - lo).max(0.01) + 0.5;
        let (b_curve, c_curve) = if self.use_curve_bc {
            (2.0 * self.brightness, self.contrast)
        } else {
            (0.0, 0.0)
        };
        let mut lut = [0u8; COLOR_FILTER_LUT_WIDTH];
        for (i, slot) in lut.iter_mut().enumerate() {
            let x = (i as f32) / 255.0;
            let mut v = if x < lo {
                0.5 * x
            } else if x > hi {
                0.5 * x + 0.5
            } else {
                (x - lo) * k + 0.5 * lo
            };
            let b_term = (0.5 - (v - 0.5) * (v - 0.5)).max(0.0).sqrt() - 0.5;
            v = (v + b_curve * b_term).clamp(0.0, 1.0);
            let d = 2.0 * v - 1.0;
            let t = d.abs();
            let s = if d < 0.0 { -1.0 } else { 1.0 };
            let c_term = (0.5 - (t - 0.5) * (t - 0.5)).max(0.0).sqrt() - 0.5;
            v = (v + c_curve * s * c_term).clamp(0.0, 1.0);
            *slot = (v * 255.0 + 0.5).clamp(0.0, 255.0).floor() as u8;
        }
        lut
    }
}

/// Row-vector 4×4 matrix matching `ffxiv_dx11.exe` (`v_out = [r, g, b, 1] * M`).
/// Translation sits in row 3 (`m[3][0..3]`), and column 3 is `[0, 0, 0, 1]`.
type RowMat4 = [[f32; 4]; 4];

fn mat_identity() -> RowMat4 {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn mat_mul(a: &RowMat4, b: &RowMat4) -> RowMat4 {
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            out[r][c] = a[r][0] * b[0][c]
                + a[r][1] * b[1][c]
                + a[r][2] * b[2][c]
                + a[r][3] * b[3][c];
        }
    }
    out
}

/// Transpose row-vector `M` into the 3 shader `dp4` rows `cFilter[0..3]`.
fn to_shader_rows(m: &RowMat4) -> [[f32; 4]; 3] {
    [
        [m[0][0], m[1][0], m[2][0], m[3][0]],
        [m[0][1], m[1][1], m[2][1], m[3][1]],
        [m[0][2], m[1][2], m[2][2], m[3][2]],
    ]
}

/// `3456c0(hue_half_turns)`: 3D RGB hue rotation around `(1, 1, 1) / sqrt(3)`.
fn mat_hue(half_turns: f32) -> RowMat4 {
    let rad = half_turns * std::f32::consts::PI;
    let (s, c) = rad.sin_cos();
    let sqrt3 = 3.0_f32.sqrt();
    let diag = (1.0 + 2.0 * c) / 3.0;
    let a = (1.0 - c + sqrt3 * s) / 3.0;
    let b = (1.0 - c - sqrt3 * s) / 3.0;
    [
        [diag, a, b, 0.0],
        [b, diag, a, 0.0],
        [a, b, diag, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// `3457b0(sat)`: saturation matrix (`s > 0: k = 1 - 1/(1.001 - s)`, `s <= 0: k = -s`).
fn mat_saturation(sat: f32) -> RowMat4 {
    let k = if sat > 0.0 {
        1.0 - 1.0 / (1.001 - sat.min(1.0))
    } else {
        -sat
    };
    let off = k / 3.0;
    let diag = 1.0 - 2.0 * off;
    [
        [diag, off, off, 0.0],
        [off, diag, off, 0.0],
        [off, off, diag, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// `345850(b)`: linear brightness (`diag = 1 - |b|`, `offset = max(b, 0)`).
fn mat_brightness(b: f32) -> RowMat4 {
    let diag = 1.0 - b.abs();
    let offset = if b >= 0.0 { b } else { 0.0 };
    [
        [diag, 0.0, 0.0, 0.0],
        [0.0, diag, 0.0, 0.0],
        [0.0, 0.0, diag, 0.0],
        [offset, offset, offset, 1.0],
    ]
}

/// `3458c0(c)`: linear contrast (`c > 0: d = max(1-c, 0.001), diag = 1/d, off = 0.5 - 0.5/d`).
fn mat_contrast(c: f32) -> RowMat4 {
    let (diag, offset) = if c > 0.0 {
        let d = (1.0 - c).max(0.001);
        (1.0 / d, -0.5 / d + 0.5)
    } else {
        let diag = 1.0 + c;
        (diag, -0.5 * diag + 0.5)
    };
    [
        [diag, 0.0, 0.0, 0.0],
        [0.0, diag, 0.0, 0.0],
        [0.0, 0.0, diag, 0.0],
        [offset, offset, offset, 1.0],
    ]
}

/// `345b20(rgb, w)`: colorize matrix `(1 - w) * I + w * (1 ⊗ rgb)` (row-vector form).
fn mat_colorize(rgb: Vec3, w: f32) -> RowMat4 {
    let inv = 1.0 - w;
    let wr = w * rgb.x;
    let wg = w * rgb.y;
    let wb = w * rgb.z;
    [
        [inv + wr, wg, wb, 0.0],
        [wr, inv + wg, wb, 0.0],
        [wr, wg, inv + wb, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// `345a50(s)`: standard sepia matrix blended with identity.
fn mat_sepia(s: f32) -> RowMat4 {
    let inv = 1.0 - s;
    [
        [inv + s * 0.393, s * 0.349, s * 0.272, 0.0],
        [s * 0.769, inv + s * 0.686, s * 0.534, 0.0],
        [s * 0.189, s * 0.168, inv + s * 0.131, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// `345980(m)`: NTSC monochrome matrix `(1 - m) * I + m * (luma ⊗ 1)`.
fn mat_monochrome(m: f32) -> RowMat4 {
    let inv = 1.0 - m;
    let r = m * 0.29891;
    let g = m * 0.58661;
    let b = m * 0.11448;
    [
        [inv + r, r, r, 0.0],
        [g, inv + g, g, 0.0],
        [b, b, inv + b, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// `345a00(v)`: invert matrix (`diag = 1 - 2v`, `offset = v`).
fn mat_invert(v: f32) -> RowMat4 {
    let diag = 1.0 - 2.0 * v;
    let _ = mat_identity();
    [
        [diag, 0.0, 0.0, 0.0],
        [0.0, diag, 0.0, 0.0],
        [0.0, 0.0, diag, 0.0],
        [v, v, v, 1.0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply_rows(rows: &[[f32; 4]; 3], rgb: Vec3) -> Vec3 {
        let v = [rgb.x, rgb.y, rgb.z, 1.0];
        let dot = |row: [f32; 4]| row[0] * v[0] + row[1] * v[1] + row[2] * v[2] + row[3] * v[3];
        Vec3::new(dot(rows[0]), dot(rows[1]), dot(rows[2]))
    }

    #[test]
    fn track9_tonemap_lut_matches_client_formula_and_studio_default() {
        let default = WeatherToneMap::default();
        assert!(default.is_studio_default(None));
        let lut = default.build_lut(None);
        // Studio analytic: q = max(1 - (1 - x/4)^4, 0.001) / max(x, 0.001)
        for i in [0usize, 1, 64, 256, 512, 1023] {
            let x = (4.0 * i as f32 / 1023.0).max(0.001);
            let expected = (1.0 - (1.0 - x / 4.0).max(0.0).powi(4)).max(0.001) / x;
            assert!(
                (lut[i] - expected).abs() < 1e-6,
                "i={i}: {} vs {expected}",
                lut[i]
            );
        }

        // Verify adaptation_rate' = 10^(rate - 1.0) and exposure' = exposure^2.
        let key = envb::ToneMapping {
            seconds: 0.0,
            adaptation_rate: 2.0,
            adapted_luminance_wxy: [0.5, 0.25, 4.0],
            tone_map_yx: [0.5, 0.75],
        };
        let tm = WeatherToneMap::from_track9_keys(key, key, 0.0);
        assert!((tm.adaptation_rate - 10.0).abs() < 1e-5);
        assert!((tm.exposure - 0.25).abs() < 1e-6);
        assert!(!tm.is_studio_default(None));
        let lut_custom = tm.build_lut(None);
        let a = (0.25_f32 / 0.18).clamp(0.25, 4.0);
        let x = (4.0_f32 * 512.0 / 1023.0).max(0.001);
        let q = (1.0_f32 - (1.0_f32 - x / 4.0).powf(a * 4.0)).max(0.001 * a) / x;
        let expected = 1.0 * 0.25 + (a * 0.5 + q * 0.5) * 0.75;
        assert!((lut_custom[512] - expected).abs() < 1e-5);
    }

    #[test]
    fn track10_identity_curve_and_matrices_are_exact() {
        let cf = WeatherColorFilter::default();
        assert!(cf.is_identity());
        let lut = cf.build_curve_lut_u8();
        for (i, &val) in lut.iter().enumerate() {
            assert_eq!(val, i as u8, "identity curve mismatch at {i}");
        }
        let rows = cf.main_matrix_rows();
        let sample = Vec3::new(0.25, 0.5, 0.75);
        assert!((apply_rows(&rows, sample) - sample).length() < 1e-6);
    }

    #[test]
    fn track10_eight_matrices_and_curve_behavior() {
        // Saturation = -1 collapses RGB to equal-weight average.
        let mut cf = WeatherColorFilter {
            saturation: -1.0,
            ..Default::default()
        };
        let rgb = Vec3::new(0.9, 0.3, 0.0);
        let desat = apply_rows(&cf.main_matrix_rows(), rgb);
        assert!((desat - Vec3::splat(0.4)).length() < 1e-5);

        // Monochrome = 1 uses NTSC weights (0.29891, 0.58661, 0.11448).
        cf = WeatherColorFilter {
            monochrome: 1.0,
            ..Default::default()
        };
        let mono = apply_rows(&cf.main_matrix_rows(), rgb);
        let luma = 0.9 * 0.29891 + 0.3 * 0.58661;
        assert!((mono - Vec3::splat(luma)).length() < 1e-5);

        // Invert = 1 maps c -> 1 - c.
        cf = WeatherColorFilter {
            invert: 1.0,
            ..Default::default()
        };
        assert!((apply_rows(&cf.main_matrix_rows(), rgb) - (Vec3::ONE - rgb)).length() < 1e-5);

        // Curve brightness/contrast preserves endpoints 0 and 255 while lifting midtones.
        cf = WeatherColorFilter {
            brightness: 0.03,
            contrast: 0.03,
            use_curve_bc: true,
            ..Default::default()
        };
        let lut = cf.build_curve_lut_u8();
        assert_eq!(lut[0], 0);
        assert_eq!(lut[255], 255);
        assert!(lut[128] > 128, "positive curve brightness must lift midtone");

        // Degenerate lo/hi gap enforces >= 0.01 without NaN.
        cf.levels_min = 0.5;
        cf.levels_max = 0.5;
        let clamped = cf.build_curve_lut_u8();
        assert!(clamped[255] >= clamped[0]);
    }

    #[test]
    fn retail_s1t1_envb_track9_and_track10_007v_decode() {
        let Some(game_dir) = [
            std::env::var_os("XIV_GAME_DIR").map(std::path::PathBuf::from),
            Some(std::path::PathBuf::from("/home/azurice/Games/ffxiv/game")),
            Some(std::path::PathBuf::from("/home/azurice/LinuxGames/ffxiv/game")),
        ]
        .into_iter()
        .flatten()
        .find(|p| p.join("sqpack").is_dir())
        else {
            return;
        };
        let mut game = crate::assets::SqPackResource::from_existing(game_dir);
        let env = crate::scene::world_environment::WorldEnvironment::from_lvb(
            &mut game,
            "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb",
            0,
            0,
            1,
        )
        .expect("s1t1 clear weather");
        let noon = env.sample(43_200.0).unwrap();
        let midnight = env.sample(0.0).unwrap();
        let tm_noon = noon.tone_map.expect("s1t1 must decode Track 9");
        let cf_noon = noon.color_filter.expect("s1t1 must decode Track 10");
        let cf_night = midnight.color_filter.expect("s1t1 night must decode Track 10");
        assert!(cf_night.has_dark_blend, "s1t1 Track 10 must decode 007V extension");
        assert!(
            (cf_night.saturation - (-0.3)).abs() < 0.05,
            "expected s1t1 night saturation near -0.3, got {}",
            cf_night.saturation
        );
        assert!(
            (cf_night.brightness - 0.03).abs() < 0.02,
            "expected s1t1 night brightness near +0.03, got {}",
            cf_night.brightness
        );
        assert!(
            (cf_night.contrast - 0.03).abs() < 0.02,
            "expected s1t1 night contrast near +0.03, got {}",
            cf_night.contrast
        );
        assert!(!cf_night.is_identity());
        assert!(tm_noon.adaptation_rate > 0.0 && tm_noon.range == 4.0);
        assert_ne!(cf_noon, cf_night);
    }
}
