//! Decoder and sampler for `hkaSplineCompressedAnimation` (tagfile v3).
//!
//! Written against the on-disk layout and the standard NURBS / quaternion
//! compression math. Every read is bounds checked and returns
//! [`TagfileError`]; malformed data never panics. FFXIV samples use POLAR32,
//! THREECOMP40 and THREECOMP48 rotation encoding with BITS8/BITS16 scalar
//! encoding. Other Havok modes are recognized but rejected during
//! [`SplineAnimation::validate`].

use std::f32::consts::FRAC_PI_2;

use super::tagfile::{Tagfile, TagfileError};

type Result<T> = std::result::Result<T, TagfileError>;

/// One sampled transform track. Quaternions are `xyzw`; translation and scale
/// are `xyz` with the fourth component preserved as stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: [f32; 4],
    pub rotation: [f32; 4],
    pub scale: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScalarCodec {
    U8,
    U16,
}

impl ScalarCodec {
    fn from_bits(bits: u8) -> Option<Self> {
        match bits {
            0 => Some(Self::U8),
            1 => Some(Self::U16),
            _ => None,
        }
    }

    fn width(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::U16 => 2,
        }
    }

    fn max(self) -> f32 {
        match self {
            Self::U8 => 255.0,
            Self::U16 => 65535.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RotationCodec {
    Polar32,
    ThreeComp40,
    ThreeComp48,
    ThreeComp24,
    Straight16,
    Raw,
}

impl RotationCodec {
    fn from_bits(bits: u8) -> Option<Self> {
        match bits {
            0 => Some(Self::Polar32),
            1 => Some(Self::ThreeComp40),
            2 => Some(Self::ThreeComp48),
            3 => Some(Self::ThreeComp24),
            4 => Some(Self::Straight16),
            5 => Some(Self::Raw),
            _ => None,
        }
    }

    fn supported(self) -> bool {
        matches!(self, Self::Polar32 | Self::ThreeComp40 | Self::ThreeComp48)
    }

    fn alignment(self) -> usize {
        match self {
            Self::Polar32 | Self::Raw => 4,
            Self::ThreeComp40 | Self::ThreeComp24 => 1,
            Self::ThreeComp48 | Self::Straight16 => 2,
        }
    }

    fn width(self) -> usize {
        match self {
            Self::Polar32 => 4,
            Self::ThreeComp40 => 5,
            Self::ThreeComp48 => 6,
            Self::ThreeComp24 => 3,
            Self::Straight16 => 2,
            Self::Raw => 16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrackCodec {
    translation: ScalarCodec,
    rotation: RotationCodec,
    scale: ScalarCodec,
}

impl TrackCodec {
    fn decode(packed: u8) -> Option<Self> {
        Some(Self {
            translation: ScalarCodec::from_bits(packed & 0x03)?,
            rotation: RotationCodec::from_bits((packed >> 2) & 0x0f)?,
            scale: ScalarCodec::from_bits((packed >> 6) & 0x03)?,
        })
    }

    fn supported(self) -> bool {
        self.rotation.supported()
    }
}

#[derive(Clone, Copy, Debug)]
struct TrackHeader {
    packed: u8,
    masks: [u8; 3],
}

/// Parsed fields of one `hkaSplineCompressedAnimation` object.
#[derive(Clone, Debug)]
pub struct SplineAnimation {
    pub duration: f32,
    pub number_of_transform_tracks: usize,
    pub num_frames: usize,
    pub num_blocks: usize,
    pub max_frames_per_block: usize,
    pub mask_and_quantization_size: u32,
    pub block_inverse_duration: f32,
    pub frame_duration: f32,
    pub block_offsets: Vec<u32>,
    pub data: Vec<u8>,
}

impl SplineAnimation {
    /// Reads the animation fields from a decoded tagfile object.
    pub fn from_tagfile(tagfile: &Tagfile, object: usize) -> Result<Self> {
        let duration = required_real(tagfile, object, "duration")?;
        let number_of_transform_tracks =
            required_count(tagfile, object, "numberOfTransformTracks")?;
        let num_frames = required_count(tagfile, object, "numFrames")?;
        let num_blocks = required_count(tagfile, object, "numBlocks")?;
        let max_frames_per_block = required_count(tagfile, object, "maxFramesPerBlock")?;
        let mask_and_quantization_size =
            required_int(tagfile, object, "maskAndQuantizationSize")? as u32;
        let block_inverse_duration = required_real(tagfile, object, "blockInverseDuration")?;
        let frame_duration = required_real(tagfile, object, "frameDuration")?;
        let block_offsets = tagfile
            .ints(object, "blockOffsets")
            .ok_or_else(|| missing_field(object, "blockOffsets"))?
            .iter()
            .map(|&offset| offset as u32)
            .collect();
        let data = tagfile
            .bytes(object, "data")
            .ok_or_else(|| missing_field(object, "data"))?
            .to_vec();

        Ok(Self {
            duration,
            number_of_transform_tracks,
            num_frames,
            num_blocks,
            max_frames_per_block,
            block_inverse_duration,
            frame_duration,
            block_offsets,
            mask_and_quantization_size,
            data,
        })
    }

    /// Rejects unusable structure and unsupported quantization before sampling.
    pub fn validate(&self) -> Result<()> {
        if !self.duration.is_finite() || self.duration <= 0.0 {
            return Err(malformed(format!("bad duration {}", self.duration)));
        }
        if self.num_frames == 0 {
            return Err(malformed("numFrames is zero"));
        }
        if self.num_blocks == 0 {
            return Err(malformed("numBlocks is zero"));
        }
        if self.max_frames_per_block < 2 {
            return Err(malformed(format!(
                "maxFramesPerBlock {} is less than 2",
                self.max_frames_per_block
            )));
        }
        if self.block_offsets.len() != self.num_blocks {
            return Err(malformed(format!(
                "blockOffsets has {} entries for {} blocks",
                self.block_offsets.len(),
                self.num_blocks
            )));
        }
        for block in 0..self.num_blocks {
            let mut masks = self.block_view(block, 0x8000_0000)?;
            for track in 0..self.number_of_transform_tracks {
                let header = read_track_header(&mut masks)?;
                let codec = TrackCodec::decode(header.packed).ok_or_else(|| {
                    malformed(format!(
                        "unknown quantization {:#04x} in block {block} track {track}",
                        header.packed
                    ))
                })?;
                if !codec.supported() {
                    return Err(malformed(format!(
                        "unsupported rotation quantization in block {block} track {track}"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Counts raw rotation/translation/scale quantization codes.
    pub fn quantization_histogram(&self) -> Result<([u32; 16], [u32; 4], [u32; 4])> {
        let mut rotation = [0u32; 16];
        let mut translation = [0u32; 4];
        let mut scale = [0u32; 4];
        for block in 0..self.num_blocks {
            let mut masks = self.block_view(block, 0x8000_0000)?;
            for _ in 0..self.number_of_transform_tracks {
                let header = read_track_header(&mut masks)?;
                translation[(header.packed & 0x03) as usize] += 1;
                rotation[((header.packed >> 2) & 0x0f) as usize] += 1;
                scale[((header.packed >> 6) & 0x03) as usize] += 1;
            }
        }
        Ok((rotation, translation, scale))
    }

    /// Samples `time_ms` and returns one transform per transform track.
    pub fn sample(&self, time_ms: f32) -> Result<Vec<Transform>> {
        if !self.duration.is_finite()
            || self.duration <= 0.0
            || self.num_frames == 0
            || self.num_blocks == 0
            || self.max_frames_per_block < 2
            || self.block_offsets.len() != self.num_blocks
        {
            return Err(malformed("animation layout is not samplable"));
        }
        if !time_ms.is_finite() {
            return Err(malformed(format!("time {time_ms} is not finite")));
        }

        let frame_float = ((time_ms / 1000.0) / self.duration) * (self.num_frames as f32 - 1.0);
        if !frame_float.is_finite() {
            return Err(malformed("frame index is not finite"));
        }
        let frame = frame_float as usize;
        let delta = frame_float - frame as f32;
        let (block, block_time, quantized_time) = self.block_and_time(frame, delta)?;

        let mut data = self.block_view(block, self.mask_and_quantization_size)?;
        let mut masks = self.block_view(block, 0x8000_0000)?;
        let mut tracks = Vec::with_capacity(self.number_of_transform_tracks);
        for _ in 0..self.number_of_transform_tracks {
            let header = read_track_header(&mut masks)?;
            let codec = TrackCodec::decode(header.packed)
                .filter(|codec| codec.supported())
                .ok_or_else(|| malformed("unsupported quantization"))?;

            let translation = sample_scalar_curve(
                &mut data,
                codec.translation,
                block_time,
                quantized_time,
                header.masks[0],
                self.frame_duration,
                [0.0, 0.0, 0.0, 0.0],
            )?;
            let rotation = sample_quaternion_curve(
                &mut data,
                codec.rotation,
                block_time,
                quantized_time,
                header.masks[1],
                self.frame_duration,
            )?;
            let scale = sample_scalar_curve(
                &mut data,
                codec.scale,
                block_time,
                quantized_time,
                header.masks[2],
                self.frame_duration,
                [1.0, 1.0, 1.0, 1.0],
            )?;
            tracks.push(Transform {
                translation,
                rotation,
                scale,
            });
        }
        Ok(tracks)
    }

    fn block_view(&self, block: usize, extra: u32) -> Result<View<'_>> {
        let offset = *self
            .block_offsets
            .get(block)
            .ok_or_else(|| malformed(format!("block {block} out of range")))?;
        let offset = offset
            .checked_add(extra & 0x7fff_ffff)
            .ok_or_else(|| malformed("block offset overflow"))? as usize;
        let bytes = self
            .data
            .get(offset..)
            .ok_or_else(|| malformed(format!("block {block} offset {offset} out of range")))?;
        Ok(View::new(bytes))
    }

    fn block_and_time(&self, frame: usize, delta: f32) -> Result<(usize, f32, u8)> {
        let frames_per_block = self.max_frames_per_block - 1;
        let block = (frame / frames_per_block).min(self.num_blocks - 1);
        let first_frame = block * frames_per_block;
        let real_frame = (frame - first_frame) as f32 + delta;
        let block_time = real_frame * self.frame_duration;
        let quantized = ((block_time * self.block_inverse_duration)
            * (self.max_frames_per_block as f32 - 1.0)) as u8;
        Ok((block, block_time, quantized))
    }
}

fn malformed(message: impl Into<String>) -> TagfileError {
    TagfileError::new(0, message)
}

fn missing_field(object: usize, name: &str) -> TagfileError {
    malformed(format!("object {object} has no valid {name}"))
}

fn required_int(tagfile: &Tagfile, object: usize, name: &str) -> Result<i32> {
    tagfile
        .int(object, name)
        .ok_or_else(|| missing_field(object, name))
}

fn required_count(tagfile: &Tagfile, object: usize, name: &str) -> Result<usize> {
    let value = required_int(tagfile, object, name)?;
    usize::try_from(value).map_err(|_| malformed(format!("{name} is negative ({value})")))
}

fn required_real(tagfile: &Tagfile, object: usize, name: &str) -> Result<f32> {
    tagfile
        .real(object, name)
        .ok_or_else(|| missing_field(object, name))
}

fn read_track_header(view: &mut View<'_>) -> Result<TrackHeader> {
    let packed = view.byte()?;
    let masks = [view.byte()?, view.byte()?, view.byte()?];
    Ok(TrackHeader { packed, masks })
}

/// Bounds-checked cursor over one block of animation data.
#[derive(Clone)]
struct View<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> View<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn remaining(&self) -> &'a [u8] {
        &self.bytes[self.at..]
    }

    fn byte(&mut self) -> Result<u8> {
        let byte = *self
            .bytes
            .get(self.at)
            .ok_or_else(|| self.error("unexpected end of block"))?;
        self.at += 1;
        Ok(byte)
    }

    fn u16(&mut self) -> Result<u16> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn f32(&mut self) -> Result<f32> {
        let bytes = self.take(4)?;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(len)
            .ok_or_else(|| self.error("read length overflow"))?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| self.error(format!("read {len} bytes past block end")))?;
        self.at = end;
        Ok(slice)
    }

    fn advance(&mut self, len: usize) -> Result<()> {
        self.take(len).map(|_| ())
    }

    fn align(&mut self, alignment: usize) -> Result<()> {
        if alignment <= 1 {
            return Ok(());
        }
        let padding = (alignment - self.at % alignment) % alignment;
        self.advance(padding)
    }

    fn error(&self, message: impl Into<String>) -> TagfileError {
        TagfileError::new(self.at, message)
    }
}

struct KnotWindow {
    last_control: usize,
    degree: usize,
    values: Vec<f32>,
    span: usize,
}

fn read_knot_window(
    view: &mut View<'_>,
    quantized_time: u8,
    frame_duration: f32,
) -> Result<KnotWindow> {
    let last_control = view.u16()? as usize;
    let degree = view.byte()? as usize;
    if !(1..=3).contains(&degree) {
        return Err(view.error(format!("unsupported spline degree {degree}")));
    }
    if degree > last_control {
        return Err(view.error(format!(
            "spline degree {degree} exceeds last control point {last_control}"
        )));
    }

    let knots = view.remaining();
    let span = locate_span(last_control, degree, quantized_time, knots)?;
    let start = span + 1 - degree;
    let window = knots
        .get(start..start + 2 * degree)
        .ok_or_else(|| view.error("knot window past block end"))?;
    let values = window
        .iter()
        .map(|&byte| f32::from(byte) * frame_duration)
        .collect();

    view.advance(last_control + degree + 2)?;
    Ok(KnotWindow {
        last_control,
        degree,
        values,
        span,
    })
}

fn locate_span(last_control: usize, degree: usize, time: u8, knots: &[u8]) -> Result<usize> {
    let end = *knots
        .get(last_control + 1)
        .ok_or_else(|| malformed("knot vector is truncated"))?;
    if time >= end {
        return Ok(last_control);
    }
    if time <= knots[0] {
        return Ok(degree);
    }

    // Largest index whose lower knot is <= time. The upper knot is then > time.
    let mut low = degree;
    let mut high = last_control + 1;
    while high - low > 1 {
        let middle = (low + high) / 2;
        let knot = *knots
            .get(middle)
            .ok_or_else(|| malformed("knot vector is truncated"))?;
        if time < knot {
            high = middle;
        } else {
            low = middle;
        }
    }
    Ok(low)
}

fn sample_scalar_curve(
    view: &mut View<'_>,
    codec: ScalarCodec,
    time: f32,
    quantized_time: u8,
    mask: u8,
    frame_duration: f32,
    identity: [f32; 4],
) -> Result<[f32; 4]> {
    let result = if mask == 0 {
        identity
    } else {
        sample_scalar_curve_inner(
            view,
            codec,
            time,
            quantized_time,
            mask,
            frame_duration,
            identity,
        )?
    };
    view.align(4)?;
    Ok(result)
}

fn sample_scalar_curve_inner(
    view: &mut View<'_>,
    codec: ScalarCodec,
    time: f32,
    quantized_time: u8,
    mask: u8,
    frame_duration: f32,
    identity: [f32; 4],
) -> Result<[f32; 4]> {
    let knots = if mask & 0xf0 != 0 {
        Some(read_knot_window(view, quantized_time, frame_duration)?)
    } else {
        None
    };
    view.align(4)?;

    let mut statics = [0.0, 0.0, 0.0, 1.0];
    let mut low = [0.0, 0.0, 0.0, 1.0];
    let mut high = [0.0, 0.0, 0.0, 1.0];
    for axis in 0..3 {
        if mask & (1 << axis) != 0 {
            statics[axis] = view.f32()?;
        } else if mask & (1 << (axis + 4)) != 0 {
            low[axis] = view.f32()?;
            high[axis] = view.f32()?;
        }
    }

    let static_mask = mask & 0x0f;
    let quantized_mask = (mask >> 4) & 0x07;
    let default_mask = !mask & !(mask >> 4) & 0x0f;

    let Some(knots) = knots else {
        let mut result = identity;
        recompose(static_mask, default_mask, statics, identity, &mut result);
        return Ok(result);
    };

    // Quantized components are packed per control point, after the knots.
    let quantized_count = quantized_mask.count_ones() as usize;
    view.align(2)?;
    let mut controls = view.clone();
    controls
        .advance(codec.width() * quantized_count * (knots.span.saturating_sub(knots.degree)))?;

    let mut points = [[0.0, 0.0, 0.0, 1.0]; 4];
    for point in points.iter_mut().take(knots.degree + 1) {
        let mut components = [0u16; 3];
        for axis in 0..3 {
            if mask & (1 << (axis + 4)) != 0 {
                components[axis] = match codec {
                    ScalarCodec::U8 => controls.byte()? as u16,
                    ScalarCodec::U16 => controls.u16()?,
                };
            }
        }
        *point = unpack_scalar(codec, low, high, components);
        recompose(static_mask, default_mask, statics, identity, point);
    }

    let result = evaluate_nurbs(time, knots.degree, &knots.values, &points)?;
    view.advance(codec.width() * quantized_count * (knots.last_control + 1))?;
    Ok(result)
}

fn unpack_scalar(
    codec: ScalarCodec,
    low: [f32; 4],
    high: [f32; 4],
    components: [u16; 3],
) -> [f32; 4] {
    let mut result = [0.0, 0.0, 0.0, 1.0];
    for axis in 0..3 {
        result[axis] =
            (f32::from(components[axis]) / codec.max()) * (high[axis] - low[axis]) + low[axis];
    }
    result
}

fn recompose(
    static_mask: u8,
    default_mask: u8,
    statics: [f32; 4],
    defaults: [f32; 4],
    target: &mut [f32; 4],
) {
    for axis in 0..4 {
        if static_mask & (1 << axis) != 0 {
            target[axis] = statics[axis];
        }
    }
    for axis in 0..4 {
        if default_mask & (1 << axis) != 0 {
            target[axis] = defaults[axis];
        }
    }
}

fn sample_quaternion_curve(
    view: &mut View<'_>,
    codec: RotationCodec,
    time: f32,
    quantized_time: u8,
    mask: u8,
    frame_duration: f32,
) -> Result<[f32; 4]> {
    let result = if mask & 0xf0 != 0 {
        let knots = read_knot_window(view, quantized_time, frame_duration)?;
        let points = read_quaternion_controls(view, codec, &knots)?;
        evaluate_nurbs(time, knots.degree, &knots.values, &points)?
    } else if mask & 0x0f != 0 {
        view.align(codec.alignment())?;
        let bytes = view.take(codec.width())?;
        unpack_quaternion(codec, bytes)?
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    view.align(4)?;
    Ok(result)
}

fn read_quaternion_controls(
    view: &mut View<'_>,
    codec: RotationCodec,
    knots: &KnotWindow,
) -> Result<[[f32; 4]; 4]> {
    view.align(codec.alignment())?;
    let stride = codec.width();
    let mut points = [[0.0, 0.0, 0.0, 1.0]; 4];
    for (offset, point) in points.iter_mut().take(knots.degree + 1).enumerate() {
        let index = offset + knots.span - knots.degree;
        let start = index
            .checked_mul(stride)
            .ok_or_else(|| view.error("quaternion offset overflow"))?;
        let bytes = view
            .remaining()
            .get(start..start + stride)
            .ok_or_else(|| view.error("quaternion control point past block end"))?;
        *point = unpack_quaternion(codec, bytes)?;
    }
    view.advance(stride * (knots.last_control + 1))?;
    Ok(points)
}

fn unpack_quaternion(codec: RotationCodec, bytes: &[u8]) -> Result<[f32; 4]> {
    match codec {
        RotationCodec::Polar32 => unpack_polar32(bytes),
        RotationCodec::ThreeComp40 => unpack_three_comp_40(bytes),
        RotationCodec::ThreeComp48 => unpack_three_comp_48(bytes),
        other => Err(malformed(format!("cannot unpack {other:?} rotations"))),
    }
}

fn unpack_polar32(bytes: &[u8]) -> Result<[f32; 4]> {
    let bytes = bytes
        .get(..4)
        .ok_or_else(|| malformed("POLAR32 needs 4 bytes"))?;
    let word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);

    let magnitude = (word & 0x3_ffff) as f32;
    let w = 1.0 - (((word >> 18) & 0x3ff) as f32 / 1023.0).powi(2);
    let root = magnitude.sqrt();
    let residual = magnitude - root * root;
    let inverse = if root == 0.0 {
        f32::MAX
    } else {
        1.0 / (root + root)
    };
    let theta = root / 511.0 * FRAC_PI_2;
    let phi = residual * inverse * FRAC_PI_2;
    let radius = (1.0 - w * w).sqrt();

    let mut result = [
        theta.sin() * phi.cos() * radius,
        theta.sin() * phi.sin() * radius,
        theta.cos() * radius,
        w,
    ];
    let signs = word >> 28;
    for (axis, value) in result.iter_mut().enumerate() {
        if signs & (1 << axis) != 0 {
            *value = -*value;
        }
    }
    Ok(result)
}

fn unpack_three_comp_40(bytes: &[u8]) -> Result<[f32; 4]> {
    let bytes = bytes
        .get(..5)
        .ok_or_else(|| malformed("THREECOMP40 needs 5 bytes"))?;
    let c0 = u16::from(bytes[0]) | (u16::from(bytes[1] & 0x0f) << 8);
    let c1 = (u16::from(bytes[1]) >> 4) | (u16::from(bytes[2]) << 4);
    let c2 = u16::from(bytes[3]) | (u16::from(bytes[4] & 0x0f) << 8);
    let missing = usize::from((bytes[4] >> 4) & 0x03);
    let negative = bytes[4] & 0x40 != 0;

    let mut result = [0.0; 4];
    let mut encoded = [c0, c1, c2].into_iter();
    for (axis, value) in result.iter_mut().enumerate() {
        if axis != missing {
            *value = (f32::from(encoded.next().unwrap_or(0)) - 2047.0) / 2895.0;
        }
    }
    let mut remaining = (1.0 - result.iter().map(|value| value * value).sum::<f32>()).sqrt();
    if negative {
        remaining = -remaining;
    }
    result[missing] = remaining;
    Ok(result)
}

fn unpack_three_comp_48(bytes: &[u8]) -> Result<[f32; 4]> {
    let bytes = bytes
        .get(..6)
        .ok_or_else(|| malformed("THREECOMP48 needs 6 bytes"))?;
    let words = [
        u16::from_le_bytes([bytes[0], bytes[1]]),
        u16::from_le_bytes([bytes[2], bytes[3]]),
        u16::from_le_bytes([bytes[4], bytes[5]]),
    ];
    let missing = usize::from(((words[1] >> 15) << 1) | (words[0] >> 15));
    let negative = words[2] & 0x8000 != 0;

    let mut result = [0.0; 4];
    let mut encoded = [words[0] & 0x7fff, words[1] & 0x7fff, words[2] & 0x7fff].into_iter();
    for (axis, value) in result.iter_mut().enumerate() {
        if axis != missing {
            *value = (f32::from(encoded.next().unwrap_or(0)) - 16383.0) / 23169.0;
        }
    }
    let mut remaining = (1.0 - result.iter().map(|value| value * value).sum::<f32>()).sqrt();
    if negative {
        remaining = -remaining;
    }
    result[missing] = remaining;
    Ok(result)
}

/// Evaluates the B-spline basis (Piegl & Tiller A3.1) for `degree + 1` points.
fn evaluate_nurbs(
    time: f32,
    degree: usize,
    knots: &[f32],
    points: &[[f32; 4]; 4],
) -> Result<[f32; 4]> {
    if !(1..=3).contains(&degree) {
        return Err(malformed(format!("unsupported spline degree {degree}")));
    }
    if knots.len() < 2 * degree {
        return Err(malformed("spline knots are missing"));
    }

    if degree == 1 {
        let span = knots[1] - knots[0];
        if span == 0.0 {
            return Err(malformed("degenerate linear knot span"));
        }
        let t = (time - knots[0]) / span;
        let mut result = [0.0; 4];
        for (axis, value) in result.iter_mut().enumerate() {
            *value = points[0][axis] + t * (points[1][axis] - points[0][axis]);
        }
        return Ok(result);
    }

    let mut basis = [0.0f32; 4];
    basis[0] = 1.0;
    let mut left = [0.0f32; 4];
    let mut right = [0.0f32; 4];
    for level in 1..=degree {
        left[level] = knots[level + degree - 1] - time;
        right[level] = time - knots[degree - level];
        let mut saved = 0.0;
        for lower in 0..level {
            let denominator = left[lower + 1] + right[level - lower];
            if denominator == 0.0 {
                return Err(malformed("degenerate knot span"));
            }
            let factor = basis[lower] / denominator;
            basis[lower] = saved + left[lower + 1] * factor;
            saved = right[level - lower] * factor;
        }
        basis[level] = saved;
    }

    let mut result = [0.0; 4];
    for (axis, value) in result.iter_mut().enumerate() {
        for level in 0..=degree {
            *value += basis[level] * points[level][axis];
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knot_window_uses_the_selected_span() {
        let bytes = [4, 0, 2, 0, 0, 0, 4, 9, 11, 11, 11];
        for (time, span, expected) in [
            (2, 2, [0.0, 0.0, 4.0, 9.0]),
            (6, 3, [0.0, 4.0, 9.0, 11.0]),
            (10, 4, [4.0, 9.0, 11.0, 11.0]),
        ] {
            let mut view = View::new(&bytes);
            let window = read_knot_window(&mut view, time, 1.0).unwrap();
            assert_eq!(
                (window.last_control, window.degree, window.span),
                (4, 2, span)
            );
            assert_eq!(window.values, expected);
            assert!(view.remaining().is_empty());
        }
    }

    #[test]
    fn later_linear_span_interpolates_between_its_control_points() {
        let bytes = [3, 0, 1, 0, 0, 4, 9, 11, 11];
        let mut view = View::new(&bytes);
        let window = read_knot_window(&mut view, 6, 1.0).unwrap();
        assert_eq!((window.degree, window.span), (1, 2));
        let result = evaluate_nurbs(
            6.0,
            1,
            &window.values,
            &[[2.0; 4], [8.0; 4], [0.0; 4], [0.0; 4]],
        )
        .unwrap();
        for value in result {
            assert!((value - 4.4).abs() < 1e-6);
        }
    }

    #[test]
    fn truncated_knots_error_instead_of_panicking() {
        for bytes in [
            &[][..],
            &[4][..],
            &[4, 0, 2, 0][..],
            &[4, 0, 2, 0, 0, 0, 4, 9, 11][..],
        ] {
            let mut view = View::new(bytes);
            assert!(read_knot_window(&mut view, 2, 1.0).is_err(), "{bytes:?}");
        }
    }

    #[test]
    fn unsupported_spline_degree_is_rejected() {
        for degree in [0u8, 4, 255] {
            let bytes = [4, 0, degree, 0, 0, 0, 4, 9, 11, 11, 11];
            let mut view = View::new(&bytes);
            assert!(read_knot_window(&mut view, 2, 1.0).is_err());
        }
    }

    #[test]
    fn three_comp_40_round_trips_its_bit_layout() {
        // Three 12-bit components with missing index 1 and a positive sign.
        let c0 = 2047 + 724; // 0.25
        let c1 = 2047 + 1448; // 0.50
        let c2 = 2047 - 724; // -0.25
        let bytes = [
            (c0 & 0xff) as u8,
            ((c0 >> 8) as u8 & 0x0f) | (((c1 & 0x0f) as u8) << 4),
            (c1 >> 4) as u8,
            (c2 & 0xff) as u8,
            ((c2 >> 8) as u8 & 0x0f) | (1 << 4),
        ];
        let result = unpack_three_comp_40(&bytes).unwrap();
        assert!((result[0] - 0.25).abs() < 1e-3);
        assert!((result[2] - 0.50).abs() < 1e-3);
        assert!((result[3] + 0.25).abs() < 1e-3);
        assert!((result[1] - 0.7906).abs() < 1e-3);
    }

    #[test]
    fn three_comp_48_round_trips_its_bit_layout() {
        let half = 16383 + 11585; // ~0.5
        let make = |missing: bool, item: u16| item | if missing { 0x8000 } else { 0 };
        let bytes = |words: [u16; 3]| {
            let mut bytes = [0u8; 6];
            for (index, word) in words.iter().enumerate() {
                bytes[index * 2..index * 2 + 2].copy_from_slice(&word.to_le_bytes());
            }
            bytes
        };

        let result = unpack_three_comp_48(&bytes([
            make(false, half),
            make(false, half),
            make(false, half),
        ]))
        .unwrap();
        for value in result {
            assert!((value - 0.5).abs() < 1e-3, "{result:?}");
        }

        let result = unpack_three_comp_48(&bytes([
            make(true, half),
            make(false, half),
            make(false, half),
        ]))
        .unwrap();
        for value in result {
            assert!((value - 0.5).abs() < 1e-3, "{result:?}");
        }
    }

    #[test]
    fn short_quaternion_inputs_are_rejected() {
        assert!(unpack_polar32(&[0, 0, 0]).is_err());
        assert!(unpack_three_comp_40(&[0; 4]).is_err());
        assert!(unpack_three_comp_48(&[0; 5]).is_err());
    }
}
