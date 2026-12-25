//! CPU-side, content-addressed asset storage.
//!
//! `Assets` is deliberately independent of `wgpu` and of the renderer. A
//! [`Scene`](crate::scene::Scene) stores [`AssetId`] values; the renderer is the
//! first component that turns those IDs into GPU handles.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::assets::formats::havok::{animation::ModelAnimationSet, skeleton::ModelSkeleton};
use crate::assets::model::{
    LoadedModel, ModelAsset, ModelBoneTable, ModelBounds, ModelMesh, ModelShapeInfo,
    ModelShapeTarget, ModelSubmeshInfo, ModelTexture, ModelVertex,
};
use crate::assets::storage::resource::ResourceError;
use crate::diagnostics::DiagnosticEvent;

/// Stable identity for immutable CPU asset content.
///
/// IDs are content hashes rather than renderer-assigned handles, so two scenes
/// that load the same model can share the renderer's GPU cache entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AssetId(pub [u8; 32]);

impl AssetId {
    pub fn from_content(bytes: &[u8]) -> Self {
        Self(FastHash256::digest(bytes))
    }

    pub fn from_key(key: &str) -> Self {
        Self::from_content(key.as_bytes())
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::LowerHex for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Display for AssetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:x}")
    }
}

/// Typed CPU asset table and loader error.
#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("missing {kind} asset {id}")]
    Missing { id: AssetId, kind: &'static str },
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("failed to load {kind} asset: {reason}")]
    Load { kind: &'static str, reason: String },
    #[error("unsupported asset specification: {reason}")]
    Unsupported { reason: String },
}

/// Fast, deterministic, platform-independent 256-bit streaming byte hasher.
///
/// Uses four independent XXH64-style 64-bit accumulator lanes processing 32
/// bytes per iteration, followed by cross-lane avalanche finalization into 32
/// bytes. Designed for content-addressed asset/texture deduplication in both
/// native and `wasm32` builds without cryptographic overhead.
#[derive(Clone)]
struct FastHash256 {
    v: [u64; 4],
    total_len: u64,
    buf: [u8; 32],
    buf_len: usize,
}

impl FastHash256 {
    const PRIME1: u64 = 0x9E37_79B1_85EB_CA87;
    const PRIME2: u64 = 0xC2B2_AE3D_27D4_EB4F;
    const PRIME3: u64 = 0x1656_67B1_9E37_79F9;
    const PRIME4: u64 = 0x85EB_CA77_C2B2_AE63;
    const PRIME5: u64 = 0x27D4_EB2F_1656_67C5;

    #[inline]
    fn new() -> Self {
        Self {
            v: [
                Self::PRIME1.wrapping_add(Self::PRIME2),
                Self::PRIME2,
                0,
                0u64.wrapping_sub(Self::PRIME1),
            ],
            total_len: 0,
            buf: [0; 32],
            buf_len: 0,
        }
    }

    #[inline]
    fn digest(bytes: &[u8]) -> [u8; 32] {
        let mut hasher = Self::new();
        hasher.update(bytes);
        hasher.finalize()
    }

    #[inline]
    fn round(acc: u64, input: u64) -> u64 {
        acc.wrapping_add(input.wrapping_mul(Self::PRIME2))
            .rotate_left(31)
            .wrapping_mul(Self::PRIME1)
    }

    #[inline]
    fn avalanche(mut h: u64) -> u64 {
        h ^= h >> 33;
        h = h.wrapping_mul(Self::PRIME2);
        h ^= h >> 29;
        h = h.wrapping_mul(Self::PRIME3);
        h ^= h >> 32;
        h
    }

    #[inline]
    fn process_block(&mut self, block: &[u8; 32]) {
        let x0 = u64::from_le_bytes(block[0..8].try_into().unwrap());
        let x1 = u64::from_le_bytes(block[8..16].try_into().unwrap());
        let x2 = u64::from_le_bytes(block[16..24].try_into().unwrap());
        let x3 = u64::from_le_bytes(block[24..32].try_into().unwrap());
        self.v[0] = Self::round(self.v[0], x0);
        self.v[1] = Self::round(self.v[1], x1);
        self.v[2] = Self::round(self.v[2], x2);
        self.v[3] = Self::round(self.v[3], x3);
    }

    fn update(&mut self, mut bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.total_len = self.total_len.wrapping_add(bytes.len() as u64);

        if self.buf_len > 0 {
            let need = 32 - self.buf_len;
            if bytes.len() < need {
                self.buf[self.buf_len..self.buf_len + bytes.len()].copy_from_slice(bytes);
                self.buf_len += bytes.len();
                return;
            }
            self.buf[self.buf_len..32].copy_from_slice(&bytes[..need]);
            let block = self.buf;
            self.process_block(&block);
            self.buf_len = 0;
            bytes = &bytes[need..];
        }

        let chunks = bytes.chunks_exact(32);
        let remainder = chunks.remainder();
        for chunk in chunks {
            let block: &[u8; 32] = chunk.try_into().unwrap();
            self.process_block(block);
        }

        if !remainder.is_empty() {
            self.buf[..remainder.len()].copy_from_slice(remainder);
            self.buf_len = remainder.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        // Fold remaining buffered bytes into the lanes.
        let mut offset = 0usize;
        let rem = self.buf_len;
        let mut lane = 0usize;
        while offset + 8 <= rem {
            let word = u64::from_le_bytes(self.buf[offset..offset + 8].try_into().unwrap());
            self.v[lane] = Self::round(self.v[lane], word);
            lane = (lane + 1) & 3;
            offset += 8;
        }
        if offset + 4 <= rem {
            let word = u64::from(u32::from_le_bytes(
                self.buf[offset..offset + 4].try_into().unwrap(),
            ));
            self.v[lane] = self.v[lane]
                .wrapping_add(word.wrapping_mul(Self::PRIME1))
                .rotate_left(23)
                .wrapping_mul(Self::PRIME2)
                .wrapping_add(Self::PRIME3);
            lane = (lane + 1) & 3;
            offset += 4;
        }
        while offset < rem {
            let byte = u64::from(self.buf[offset]);
            self.v[lane] = self.v[lane]
                .wrapping_add(byte.wrapping_mul(Self::PRIME5))
                .rotate_left(11)
                .wrapping_mul(Self::PRIME1);
            lane = (lane + 1) & 3;
            offset += 1;
        }

        let len = self.total_len;
        let mix = self.v[0]
            .rotate_left(1)
            .wrapping_add(self.v[1].rotate_left(7))
            .wrapping_add(self.v[2].rotate_left(12))
            .wrapping_add(self.v[3].rotate_left(18))
            .wrapping_add(len);

        let w0 = Self::avalanche(mix ^ self.v[0].wrapping_mul(Self::PRIME1) ^ Self::PRIME4);
        let w1 = Self::avalanche(
            mix.rotate_left(17) ^ self.v[1].wrapping_mul(Self::PRIME2) ^ Self::PRIME5,
        );
        let w2 = Self::avalanche(
            mix.rotate_left(31) ^ self.v[2].wrapping_mul(Self::PRIME3) ^ Self::PRIME1,
        );
        let w3 = Self::avalanche(
            mix.rotate_left(47) ^ self.v[3].wrapping_mul(Self::PRIME4) ^ Self::PRIME2,
        );

        let mut out = [0u8; 32];
        out[0..8].copy_from_slice(&w0.to_le_bytes());
        out[8..16].copy_from_slice(&w1.to_le_bytes());
        out[16..24].copy_from_slice(&w2.to_le_bytes());
        out[24..32].copy_from_slice(&w3.to_le_bytes());
        out
    }

    #[inline]
    fn write_u8(&mut self, value: u8) {
        self.update(&[value]);
    }

    #[inline]
    fn write_u16(&mut self, value: u16) {
        self.update(&value.to_le_bytes());
    }

    #[inline]
    fn write_u32(&mut self, value: u32) {
        self.update(&value.to_le_bytes());
    }

    #[inline]
    fn write_u64(&mut self, value: u64) {
        self.update(&value.to_le_bytes());
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    #[inline]
    fn write_str(&mut self, s: &str) {
        self.write_usize(s.len());
        self.update(s.as_bytes());
    }

    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_usize(bytes.len());
        self.update(bytes);
    }

    #[inline]
    fn write_f32(&mut self, value: f32) {
        self.write_u32(canonical_f32_bits(value));
    }

    #[inline]
    fn write_f64(&mut self, value: f64) {
        self.write_u64(canonical_f64_bits(value));
    }

    #[inline]
    fn write_f32_slice(&mut self, values: &[f32]) {
        for &value in values {
            self.write_f32(value);
        }
    }

    #[inline]
    fn write_u16_slice(&mut self, values: &[u16]) {
        self.write_usize(values.len());
        #[cfg(target_endian = "little")]
        {
            self.update(bytemuck::cast_slice(values));
        }
        #[cfg(not(target_endian = "little"))]
        {
            for &value in values {
                self.write_u16(value);
            }
        }
    }

    #[inline]
    fn write_u32_slice(&mut self, values: &[u32]) {
        self.write_usize(values.len());
        #[cfg(target_endian = "little")]
        {
            self.update(bytemuck::cast_slice(values));
        }
        #[cfg(not(target_endian = "little"))]
        {
            for &value in values {
                self.write_u32(value);
            }
        }
    }
}

#[inline(always)]
fn canonical_f32_bits(value: f32) -> u32 {
    let bits = value.to_bits();
    let abs = bits & 0x7fff_ffff;
    if abs == 0 {
        0 // normalize -0.0 and +0.0 identically
    } else if abs > 0x7f80_0000 {
        0x7fc0_0000 // canonical quiet NaN
    } else {
        bits
    }
}

#[inline(always)]
fn canonical_f32_word(bits: u32) -> u32 {
    let abs = bits & 0x7fff_ffff;
    if abs == 0 {
        0
    } else if abs > 0x7f80_0000 {
        0x7fc0_0000
    } else {
        bits
    }
}

#[inline(always)]
fn word_needs_f32_canonicalization(bits: u32) -> bool {
    bits == 0x8000_0000 || (bits & 0x7fff_ffff) > 0x7f80_0000
}

#[inline]
fn canonical_f64_bits(value: f64) -> u64 {
    if value == 0.0 {
        0
    } else if value.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        value.to_bits()
    }
}

/// Zero-allocation binary `serde::Serializer` feeding canonical primitive bytes
/// directly into [`FastHash256`] without JSON string formatting.
struct BinaryHashSerializer<'a>(&'a mut FastHash256);

#[derive(Debug)]
struct HashSerializeError;

impl fmt::Display for HashSerializeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("binary hash serialization error")
    }
}

impl std::error::Error for HashSerializeError {}

impl serde::ser::Error for HashSerializeError {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Self
    }
}

impl<'a> serde::Serializer for &'a mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, v: bool) -> Result<(), Self::Error> {
        self.0.write_u8(u8::from(v));
        Ok(())
    }

    fn serialize_i8(self, v: i8) -> Result<(), Self::Error> {
        self.0.write_u8(v as u8);
        Ok(())
    }

    fn serialize_i16(self, v: i16) -> Result<(), Self::Error> {
        self.0.write_u16(v as u16);
        Ok(())
    }

    fn serialize_i32(self, v: i32) -> Result<(), Self::Error> {
        self.0.write_u32(v as u32);
        Ok(())
    }

    fn serialize_i64(self, v: i64) -> Result<(), Self::Error> {
        self.0.write_u64(v as u64);
        Ok(())
    }

    fn serialize_u8(self, v: u8) -> Result<(), Self::Error> {
        self.0.write_u8(v);
        Ok(())
    }

    fn serialize_u16(self, v: u16) -> Result<(), Self::Error> {
        self.0.write_u16(v);
        Ok(())
    }

    fn serialize_u32(self, v: u32) -> Result<(), Self::Error> {
        self.0.write_u32(v);
        Ok(())
    }

    fn serialize_u64(self, v: u64) -> Result<(), Self::Error> {
        self.0.write_u64(v);
        Ok(())
    }

    fn serialize_f32(self, v: f32) -> Result<(), Self::Error> {
        self.0.write_f32(v);
        Ok(())
    }

    fn serialize_f64(self, v: f64) -> Result<(), Self::Error> {
        self.0.write_f64(v);
        Ok(())
    }

    fn serialize_char(self, v: char) -> Result<(), Self::Error> {
        self.0.write_u32(v as u32);
        Ok(())
    }

    fn serialize_str(self, v: &str) -> Result<(), Self::Error> {
        self.0.write_str(v);
        Ok(())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), Self::Error> {
        self.0.write_bytes(v);
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Self::Error> {
        self.0.write_u8(0);
        Ok(())
    }

    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<(), Self::Error> {
        self.0.write_u8(1);
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Self::Error> {
        self.0.write_u8(0xAA);
        Ok(())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Self::Error> {
        self.0.write_u8(0xAB);
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
    ) -> Result<(), Self::Error> {
        self.0.write_u32(variant_index);
        Ok(())
    }

    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        self.0.write_u32(variant_index);
        value.serialize(self)
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        self.0.write_u8(0xC0);
        if let Some(len) = len {
            self.0.write_usize(len);
        }
        Ok(self)
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        self.0.write_usize(len);
        Ok(self)
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        self.0.write_usize(len);
        Ok(self)
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        self.0.write_u32(variant_index);
        self.0.write_usize(len);
        Ok(self)
    }

    fn serialize_map(self, len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        self.0.write_u8(0xC1);
        if let Some(len) = len {
            self.0.write_usize(len);
        }
        Ok(self)
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        self.0.write_usize(len);
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        variant_index: u32,
        _variant: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        self.0.write_u32(variant_index);
        self.0.write_usize(len);
        Ok(self)
    }
}

impl serde::ser::SerializeSeq for &mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Self::Error> {
        self.0.write_u8(0xDF);
        Ok(())
    }
}

impl serde::ser::SerializeTuple for &mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;

    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl serde::ser::SerializeTupleStruct for &mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl serde::ser::SerializeTupleVariant for &mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;

    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl serde::ser::SerializeMap for &mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;

    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        key.serialize(&mut **self)
    }

    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Self::Error> {
        self.0.write_u8(0xDE);
        Ok(())
    }
}

impl serde::ser::SerializeStruct for &mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl serde::ser::SerializeStructVariant for &mut BinaryHashSerializer<'_> {
    type Ok = ();
    type Error = HashSerializeError;

    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        value.serialize(&mut **self)
    }

    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

fn hash_serialize<T: Serialize + ?Sized>(hasher: &mut FastHash256, value: &T) {
    let mut serializer = BinaryHashSerializer(hasher);
    let _ = value.serialize(&mut serializer);
}

fn hash_bounds(hasher: &mut FastHash256, bounds: &ModelBounds) {
    hasher.write_f32_slice(&bounds.min);
    hasher.write_f32_slice(&bounds.max);
    hasher.write_f32_slice(&bounds.center);
    hasher.write_f32(bounds.radius);
}

fn hash_submesh(hasher: &mut FastHash256, submesh: &ModelSubmeshInfo) {
    hasher.write_usize(submesh.index);
    hasher.write_usize(submesh.table_index);
    hasher.write_u32(submesh.attribute_index_mask);
    match submesh.imc_attribute_mask {
        Some(mask) => {
            hasher.write_u8(1);
            hasher.write_u16(mask);
        }
        None => hasher.write_u8(0),
    }
    hasher.write_str(&submesh.attribute_index_mask_hex);
    hasher.write_usize(submesh.attribute_names.len());
    for name in &submesh.attribute_names {
        hasher.write_str(name);
    }
    hasher.write_u16(submesh.bone_start_index);
    hasher.write_u16(submesh.bone_count);
}

fn hash_shape_info(hasher: &mut FastHash256, shape: &ModelShapeInfo) {
    hasher.write_usize(shape.index);
    match &shape.name {
        Some(name) => {
            hasher.write_u8(1);
            hasher.write_str(name);
        }
        None => hasher.write_u8(0),
    }
    hasher.write_u32(shape.shape_index_mask);
    hasher.write_str(&shape.shape_index_mask_hex);
    hasher.write_usize(shape.shape_mesh_index);
    hasher.write_u32(shape.shape_value_count);
}

fn hash_shape_target(hasher: &mut FastHash256, target: &ModelShapeTarget) {
    hash_shape_info(hasher, &target.shape);
    hasher.write_usize(target.vertex_deltas.len());
    for delta in &target.vertex_deltas {
        hasher.write_u32(delta.vertex_index);
        hasher.write_f32_slice(&delta.position);
        hasher.write_f32_slice(&delta.normal);
    }
}

fn hash_bone_table(hasher: &mut FastHash256, table: &ModelBoneTable) {
    hasher.write_usize(table.index);
    hasher.write_u32(table.bone_count);
    hasher.write_u16_slice(&table.bone_indices);
    hasher.write_usize(table.bone_names.len());
    for name in &table.bone_names {
        match name {
            Some(name) => {
                hasher.write_u8(1);
                hasher.write_str(name);
            }
            None => hasher.write_u8(0),
        }
    }
}

#[inline]
fn hash_vertex(hasher: &mut FastHash256, vertex: &ModelVertex) {
    // Pack the always-present float fields (22 * 4 = 88 bytes) in one contiguous
    // stack buffer to hit FastHash256's 32-byte block loop directly.
    let mut fixed = [0u32; 22];
    fixed[0] = canonical_f32_bits(vertex.position[0]);
    fixed[1] = canonical_f32_bits(vertex.position[1]);
    fixed[2] = canonical_f32_bits(vertex.position[2]);
    fixed[3] = canonical_f32_bits(vertex.normal[0]);
    fixed[4] = canonical_f32_bits(vertex.normal[1]);
    fixed[5] = canonical_f32_bits(vertex.normal[2]);
    fixed[6] = canonical_f32_bits(vertex.uv0[0]);
    fixed[7] = canonical_f32_bits(vertex.uv0[1]);
    fixed[8] = canonical_f32_bits(vertex.uv1[0]);
    fixed[9] = canonical_f32_bits(vertex.uv1[1]);
    fixed[10] = canonical_f32_bits(vertex.uv2[0]);
    fixed[11] = canonical_f32_bits(vertex.uv2[1]);
    fixed[12] = canonical_f32_bits(vertex.uv3[0]);
    fixed[13] = canonical_f32_bits(vertex.uv3[1]);
    fixed[14] = canonical_f32_bits(vertex.bitangent[0]);
    fixed[15] = canonical_f32_bits(vertex.bitangent[1]);
    fixed[16] = canonical_f32_bits(vertex.bitangent[2]);
    fixed[17] = canonical_f32_bits(vertex.bitangent[3]);
    fixed[18] = canonical_f32_bits(vertex.color[0]);
    fixed[19] = canonical_f32_bits(vertex.color[1]);
    fixed[20] = canonical_f32_bits(vertex.color[2]);
    fixed[21] = canonical_f32_bits(vertex.color[3]);
    #[cfg(target_endian = "little")]
    hasher.update(bytemuck::cast_slice(&fixed));
    #[cfg(not(target_endian = "little"))]
    for word in fixed {
        hasher.write_u32(word);
    }

    let presence: u16 = u16::from(vertex.blend_weights.is_some())
        | (u16::from(vertex.blend_indices.is_some()) << 1)
        | (u16::from(vertex.texcoord2.is_some()) << 2)
        | (u16::from(vertex.texcoord5.is_some()) << 3)
        | (u16::from(vertex.normal1.is_some()) << 4)
        | (u16::from(vertex.bitangent1.is_some()) << 5)
        | (u16::from(vertex.color1.is_some()) << 6)
        | (u16::from(vertex.flow0.is_some()) << 7)
        | (u16::from(vertex.flow1.is_some()) << 8);
    hasher.write_u16(presence);

    if let Some(weights) = vertex.blend_weights {
        hasher.write_u8(weights.count);
        hasher.write_f32_slice(&weights.values);
    }
    if let Some(indices) = vertex.blend_indices {
        hasher.write_u8(indices.count);
        hasher.update(&indices.values);
    }
    if let Some(uv) = vertex.texcoord2 {
        hasher.write_f32_slice(&uv);
    }
    if let Some(tc5) = vertex.texcoord5 {
        hasher.write_f32_slice(&tc5);
    }
    if let Some(n1) = vertex.normal1 {
        hasher.write_f32_slice(&n1);
    }
    if let Some(b1) = vertex.bitangent1 {
        hasher.write_f32_slice(&b1);
    }
    if let Some(c1) = vertex.color1 {
        hasher.write_f32_slice(&c1);
    }
    if let Some(f0) = vertex.flow0 {
        hasher.write_f32_slice(&f0);
    }
    if let Some(f1) = vertex.flow1 {
        hasher.write_f32_slice(&f1);
    }
}

fn hash_mesh(hasher: &mut FastHash256, mesh: &ModelMesh) {
    hasher.write_u8(mesh.lod.level);
    for range in mesh.lod.ranges {
        match range {
            Some(value) => {
                hasher.write_u8(1);
                hasher.write_f32(value);
            }
            None => hasher.write_u8(0),
        }
    }
    hasher.write_str(&mesh.path);
    hasher.write_u32(mesh.part_index);
    match &mesh.mesh_category {
        Some(category) => {
            hasher.write_u8(1);
            hasher.write_str(category);
        }
        None => hasher.write_u8(0),
    }
    match &mesh.submesh {
        Some(submesh) => {
            hasher.write_u8(1);
            hash_submesh(hasher, submesh);
        }
        None => hasher.write_u8(0),
    }
    hasher.write_usize(mesh.shape_influences.len());
    for info in &mesh.shape_influences {
        hash_shape_info(hasher, info);
    }
    hasher.write_usize(mesh.shape_targets.len());
    for target in &mesh.shape_targets {
        hash_shape_target(hasher, target);
    }
    hasher.write_u16(mesh.material_index);
    hasher.write_usize(mesh.material_slot);
    hasher.write_str(&mesh.material_name);
    hasher.write_f32_slice(&mesh.color);
    match &mesh.bone_table {
        Some(table) => {
            hasher.write_u8(1);
            hash_bone_table(hasher, table);
        }
        None => hasher.write_u8(0),
    }
    hasher.write_usize(mesh.vertices.len());
    for vertex in &mesh.vertices {
        hash_vertex(hasher, vertex);
    }
    hasher.write_u32_slice(&mesh.indices);
}

/// Compute the exact same [`AssetId`] as [`model_asset_content_id_with_textures`]
/// using already-hashed `texture_ids` to avoid re-hashing megabytes of unchanged
/// pixel payloads during incremental slot swaps.
pub(crate) fn model_asset_content_id_from_texture_ids(
    model: &ModelAsset,
    texture_ids: &[AssetId],
) -> AssetId {
    debug_assert_eq!(model.textures.len(), texture_ids.len());
    let mut hasher = FastHash256::new();
    hash_bounds(&mut hasher, &model.bounds);
    hash_serialize(&mut hasher, &model.materials);

    hasher.write_usize(model.meshes.len());
    for mesh in &model.meshes {
        hash_mesh(&mut hasher, mesh);
    }
    hasher.write_u16_slice(&model.mesh_components);

    hasher.write_usize(model.textures.len());
    for (texture, payload_id) in model.textures.iter().zip(texture_ids.iter()) {
        hasher.write_str(&texture.path);
        hash_serialize(&mut hasher, &texture.kind);
        hash_serialize(&mut hasher, &texture.texel_layout);
        hasher.update(payload_id.as_bytes());
    }

    AssetId(hasher.finalize())
}

/// Compute a deterministic 256-bit content hash for a [`ModelAsset`] together
/// with each texture's payload fingerprint so downstream GPU texture caches
/// never re-hash the same pixel buffers.
pub(crate) fn model_asset_content_id_with_textures(
    model: &ModelAsset,
) -> (AssetId, Vec<AssetId>) {
    let texture_ids: Vec<AssetId> = model.textures.iter().map(texture_payload_id).collect();
    let id = model_asset_content_id_from_texture_ids(model, &texture_ids);
    (id, texture_ids)
}

/// Compute a deterministic content hash for a [`ModelAsset`] directly from
/// native binary fields without JSON serialization or cryptographic hashing.
pub fn model_asset_content_id(model: &ModelAsset) -> AssetId {
    model_asset_content_id_with_textures(model).0
}

/// Identity of texture pixels and mip layout, independent of the assigning material or path.
pub(crate) fn texture_payload_id(texture: &ModelTexture) -> AssetId {
    let mut hasher = FastHash256::new();
    hash_texture_payload(&mut hasher, texture);
    AssetId(hasher.finalize())
}

fn hash_texture_payload(hasher: &mut FastHash256, texture: &ModelTexture) {
    hasher.write_u16(texture.width);
    hasher.write_u16(texture.height);
    hasher.write_u16(texture.array_size);
    hasher.write_u16(texture.array_layer_height);
    hasher.write_bytes(&texture.rgba);
    match &texture.rgba_f32 {
        Some(pixels) => {
            hasher.write_u8(1);
            hasher.write_usize(pixels.len());
            #[cfg(target_endian = "little")]
            {
                let words: &[u32] = bytemuck::cast_slice(pixels);
                const BLOCK_WORDS: usize = 256;
                let mut scratch = [0u32; BLOCK_WORDS];
                for block in words.chunks(BLOCK_WORDS) {
                    if block.iter().any(|&w| word_needs_f32_canonicalization(w)) {
                        for (dst, &src) in scratch.iter_mut().zip(block) {
                            *dst = canonical_f32_word(src);
                        }
                        hasher.update(bytemuck::cast_slice(&scratch[..block.len()]));
                    } else {
                        hasher.update(bytemuck::cast_slice(block));
                    }
                }
            }
            #[cfg(not(target_endian = "little"))]
            {
                for pixel in pixels {
                    hasher.write_f32_slice(pixel);
                }
            }
        }
        None => hasher.write_u8(0),
    }
    hasher.write_usize(texture.cube_mips.len());
    for mip in &texture.cube_mips {
        hasher.write_bytes(mip);
    }
    match &texture.bc {
        Some(bc) => {
            hasher.write_u8(1);
            hash_serialize(hasher, &bc.format);
            hasher.write_usize(bc.mips.len());
            for mip in &bc.mips {
                hasher.write_u16(mip.width);
                hasher.write_u16(mip.height);
                hasher.write_bytes(&mip.data);
            }
        }
        None => hasher.write_u8(0),
    }
}

/// Typed CPU asset tables. GPU resources live exclusively in the renderer.
#[derive(Debug, Default)]
pub struct Assets {
    models: HashMap<AssetId, ModelAsset>,
    model_texture_ids: HashMap<AssetId, Vec<AssetId>>,
    skeletons: HashMap<AssetId, ModelSkeleton>,
    animations: HashMap<AssetId, ModelAnimationSet>,
}

impl Assets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a renderable model (`ModelAsset`, `LoadedModel`, or `ModelData`)
    /// keyed by its visual content hash.
    pub fn insert_model(&mut self, model: impl Into<ModelAsset>) -> AssetId {
        let asset = model.into();
        let (id, texture_ids) = model_asset_content_id_with_textures(&asset);
        self.models.insert(id, asset);
        self.model_texture_ids.insert(id, texture_ids);
        id
    }

    /// Insert a model using precomputed per-texture payload fingerprints,
    /// producing the exact same visual [`AssetId`] without re-hashing texture pixels.
    pub(crate) fn insert_model_with_precomputed_texture_ids(
        &mut self,
        model: impl Into<ModelAsset>,
        texture_ids: Vec<AssetId>,
    ) -> AssetId {
        let asset = model.into();
        let (id, texture_ids) = if texture_ids.len() == asset.textures.len() {
            let id = model_asset_content_id_from_texture_ids(&asset, &texture_ids);
            (id, texture_ids)
        } else {
            model_asset_content_id_with_textures(&asset)
        };
        self.models.insert(id, asset);
        self.model_texture_ids.insert(id, texture_ids);
        id
    }

    /// Mutate `id`'s materials in place without cloning vertices or textures,
    /// re-keying the entry under a fast derived [`AssetId`] (O(materials)).
    /// Caller must ensure no other live entity depends on the old `id`.
    pub(crate) fn mutate_model_materials_in_place<F>(
        &mut self,
        id: AssetId,
        mutate: F,
    ) -> Result<AssetId, AssetError>
    where
        F: FnOnce(&mut [crate::assets::model::ModelMaterial]),
    {
        let mut asset = self
            .models
            .remove(&id)
            .ok_or(AssetError::Missing { id, kind: "model" })?;
        let texture_ids = self.model_texture_ids.remove(&id);
        mutate(&mut asset.materials);
        let mut hasher = FastHash256::new();
        hasher.update(b"in-place-material-v1");
        hasher.update(id.as_bytes());
        hash_serialize(&mut hasher, &asset.materials);
        let new_id = AssetId(hasher.finalize());
        self.models.insert(new_id, asset);
        if let Some(ids) = texture_ids {
            self.model_texture_ids.insert(new_id, ids);
        }
        Ok(new_id)
    }

    /// Insert a [`LoadedModel`] and return both its visual [`AssetId`] and its
    /// structured [`DiagnosticEvent`]s.
    pub fn insert_loaded_model(&mut self, model: LoadedModel) -> (AssetId, Vec<DiagnosticEvent>) {
        let diagnostics = model.diagnostic_events();
        let id = self.insert_model(model);
        (id, diagnostics)
    }

    pub fn insert_model_with_id(&mut self, id: AssetId, model: impl Into<ModelAsset>) -> AssetId {
        self.models.insert(id, model.into());
        self.model_texture_ids.remove(&id);
        id
    }

    /// Precomputed texture payload fingerprints computed when `id` was inserted
    /// via [`Assets::insert_model`], avoiding a second full-texture hash pass
    /// during GPU upload.
    pub(crate) fn model_texture_ids(&self, id: AssetId) -> Option<&[AssetId]> {
        self.model_texture_ids.get(&id).map(Vec::as_slice)
    }

    /// Intern a decoded rig, including its per-character body scaling.
    pub fn intern_skeleton(&mut self, skeleton: ModelSkeleton) -> AssetId {
        let mut hash = FastHash256::new();
        hash.write_usize(skeleton.bone_names.len());
        for name in &skeleton.bone_names {
            hash.write_str(name);
        }
        hash.write_usize(skeleton.parent_indices.len());
        for &parent in &skeleton.parent_indices {
            hash.write_u16(parent as u16);
        }
        hash.write_usize(skeleton.rest_pose.len());
        for bone in &skeleton.rest_pose {
            hash.write_f32_slice(&bone.translation);
            hash.write_f32_slice(&bone.rotation);
            hash.write_f32_slice(&bone.scale);
        }
        match skeleton.body_scaling {
            Some(scaling) => {
                hash.write_u8(1);
                hash.write_f32(scaling.height);
                hash.write_f32(scaling.tail);
                hash.write_f32_slice(&scaling.bust);
            }
            None => hash.write_u8(0),
        }
        let id = AssetId(hash.finalize());
        self.skeletons.entry(id).or_insert(skeleton);
        id
    }

    pub fn insert_skeleton(&mut self, id: AssetId, skeleton: ModelSkeleton) -> AssetId {
        self.skeletons.insert(id, skeleton);
        id
    }

    pub fn insert_animations(&mut self, id: AssetId, animations: ModelAnimationSet) -> AssetId {
        self.animations.insert(id, animations);
        id
    }

    pub fn model(&self, id: AssetId) -> Result<&ModelAsset, AssetError> {
        self.models
            .get(&id)
            .ok_or(AssetError::Missing { id, kind: "model" })
    }

    pub fn skeleton(&self, id: AssetId) -> Result<&ModelSkeleton, AssetError> {
        self.skeletons.get(&id).ok_or(AssetError::Missing {
            id,
            kind: "skeleton",
        })
    }

    pub fn animations(&self, id: AssetId) -> Result<&ModelAnimationSet, AssetError> {
        self.animations.get(&id).ok_or(AssetError::Missing {
            id,
            kind: "animation",
        })
    }

    pub fn contains_model(&self, id: AssetId) -> bool {
        self.models.contains_key(&id)
    }

    pub fn contains_skeleton(&self, id: AssetId) -> bool {
        self.skeletons.contains_key(&id)
    }

    pub fn contains_animations(&self, id: AssetId) -> bool {
        self.animations.contains_key(&id)
    }

    pub fn remove_model(&mut self, id: AssetId) -> Option<ModelAsset> {
        self.model_texture_ids.remove(&id);
        self.models.remove(&id)
    }

    pub fn remove_skeleton(&mut self, id: AssetId) -> Option<ModelSkeleton> {
        self.skeletons.remove(&id)
    }

    pub fn remove_animations(&mut self, id: AssetId) -> Option<ModelAnimationSet> {
        self.animations.remove(&id)
    }

    pub fn clear(&mut self) {
        self.models.clear();
        self.model_texture_ids.clear();
        self.skeletons.clear();
        self.animations.clear();
    }

    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    pub fn skeleton_count(&self) -> usize {
        self.skeletons.len()
    }

    pub fn animation_count(&self) -> usize {
        self.animations.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::model::{ModelMeshLod, ModelTextureKind};

    fn loaded_model() -> LoadedModel {
        crate::scene::empty_model_data()
    }

    fn rich_model_asset() -> ModelAsset {
        ModelAsset {
            bounds: ModelBounds {
                min: [-1.0, 0.0, -1.0],
                max: [1.0, 2.0, 1.0],
                center: [0.0, 1.0, 0.0],
                radius: 1.5,
            },
            materials: vec![crate::render::model::fallback_material()],
            textures: vec![ModelTexture {
                path: "chara/equipment/e0001/texture/base.tex".into(),
                kind: ModelTextureKind::BaseColor,
                texel_layout: Default::default(),
                width: 2,
                height: 2,
                array_size: 1,
                array_layer_height: 2,
                cube_mips: Vec::new(),
                rgba: vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255],
                rgba_f32: Some(vec![[0.25, 0.5, 0.75, 1.0]; 4]),
                bc: None,
            }],
            meshes: vec![ModelMesh {
                lod: ModelMeshLod::default(),
                path: "chara/equipment/e0001/model/top.mdl".into(),
                part_index: 0,
                mesh_category: None,
                submesh: None,
                shape_influences: Vec::new(),
                shape_targets: Vec::new(),
                material_index: 0,
                material_slot: 0,
                material_name: "mt_top_a".into(),
                color: [1.0, 1.0, 1.0],
                bone_table: None,
                vertices: vec![
                    ModelVertex {
                        position: [0.0, 0.0, 0.0],
                        blend_weights: None,
                        blend_indices: None,
                        normal: [0.0, 1.0, 0.0],
                        uv0: [0.0, 0.0],
                        uv1: [0.0, 0.0],
                        uv2: [0.0, 0.0],
                        uv3: [0.0, 0.0],
                        texcoord2: None,
                        texcoord5: None,
                        bitangent: [1.0, 0.0, 0.0, 1.0],
                        normal1: None,
                        bitangent1: None,
                        color: [1.0, 1.0, 1.0, 1.0],
                        color1: None,
                        flow0: None,
                        flow1: None,
                    },
                    ModelVertex {
                        position: [1.0, 0.0, 0.0],
                        blend_weights: None,
                        blend_indices: None,
                        normal: [0.0, 1.0, 0.0],
                        uv0: [1.0, 0.0],
                        uv1: [0.0, 0.0],
                        uv2: [0.0, 0.0],
                        uv3: [0.0, 0.0],
                        texcoord2: None,
                        texcoord5: None,
                        bitangent: [1.0, 0.0, 0.0, 1.0],
                        normal1: None,
                        bitangent1: None,
                        color: [1.0, 1.0, 1.0, 1.0],
                        color1: None,
                        flow0: None,
                        flow1: None,
                    },
                    ModelVertex {
                        position: [0.0, 1.0, 0.0],
                        blend_weights: None,
                        blend_indices: None,
                        normal: [0.0, 1.0, 0.0],
                        uv0: [0.0, 1.0],
                        uv1: [0.0, 0.0],
                        uv2: [0.0, 0.0],
                        uv3: [0.0, 0.0],
                        texcoord2: None,
                        texcoord5: None,
                        bitangent: [1.0, 0.0, 0.0, 1.0],
                        normal1: None,
                        bitangent1: None,
                        color: [1.0, 1.0, 1.0, 1.0],
                        color1: None,
                        flow0: None,
                        flow1: None,
                    },
                ],
                indices: vec![0, 1, 2],
            }],
            mesh_components: vec![0],
        }
    }

    #[test]
    fn fast_hash_is_streaming_invariant() {
        let data: Vec<u8> = (0..137u8).map(|i| i.wrapping_mul(37).wrapping_add(11)).collect();
        let full = FastHash256::digest(&data);
        for split in 0..=data.len() {
            let mut h = FastHash256::new();
            h.update(&data[..split]);
            h.update(&data[split..]);
            assert_eq!(h.finalize(), full, "split at {split}");
        }
        // Single-byte feeding matches bulk feeding.
        let mut h = FastHash256::new();
        for &b in &data {
            h.update(&[b]);
        }
        assert_eq!(h.finalize(), full);
    }

    #[test]
    fn identical_model_content_gets_the_same_id() {
        let mut assets = Assets::default();
        let a = assets.insert_model(loaded_model());
        let b = assets.insert_model(loaded_model());
        assert_eq!(a, b);
        assert_eq!(assets.model_count(), 1);
    }

    #[test]
    fn display_metadata_does_not_break_visual_reuse() {
        let mut assets = Assets::default();
        let mut first = loaded_model();
        first.item_name = "first".into();
        let a = assets.insert_model(first);
        let mut second = loaded_model();
        second.item_name = "second".into();
        let b = assets.insert_model(second);
        assert_eq!(a, b);
    }

    #[test]
    fn missing_assets_are_typed_errors() {
        let assets = Assets::default();
        let id = AssetId::from_key("missing");
        assert!(matches!(
            assets.model(id),
            Err(AssetError::Missing { kind: "model", .. })
        ));
    }

    #[test]
    fn content_id_detects_single_vertex_material_stain_and_pixel_mutations() {
        let base = rich_model_asset();
        let base_id = model_asset_content_id(&base);

        // Identical clone produces identical key.
        assert_eq!(model_asset_content_id(&base.clone()), base_id);

        // Single vertex mutation changes key.
        let mut vertex_changed = base.clone();
        vertex_changed.meshes[0].vertices[1].position[0] += 0.0001;
        assert_ne!(model_asset_content_id(&vertex_changed), base_id);

        // Single index mutation changes key.
        let mut index_changed = base.clone();
        index_changed.meshes[0].indices[2] = 1;
        assert_ne!(model_asset_content_id(&index_changed), base_id);

        // Material / dye parameter mutation changes key.
        let mut material_changed = base.clone();
        material_changed.materials[0].diffuse_color[0] = 0.5;
        assert_ne!(model_asset_content_id(&material_changed), base_id);

        let mut stain_changed = base.clone();
        stain_changed.materials[0].roughness = 0.42;
        assert_ne!(model_asset_content_id(&stain_changed), base_id);

        // Single texture pixel mutation changes both texture payload ID and model ID.
        let mut pixel_changed = base.clone();
        pixel_changed.textures[0].rgba[7] ^= 1;
        assert_ne!(
            texture_payload_id(&pixel_changed.textures[0]),
            texture_payload_id(&base.textures[0])
        );
        assert_ne!(model_asset_content_id(&pixel_changed), base_id);

        // Single float texel mutation changes both texture payload ID and model ID.
        let mut float_changed = base.clone();
        float_changed.textures[0].rgba_f32.as_mut().unwrap()[2][1] = 0.501;
        assert_ne!(
            texture_payload_id(&float_changed.textures[0]),
            texture_payload_id(&base.textures[0])
        );
        assert_ne!(model_asset_content_id(&float_changed), base_id);
    }

    #[test]
    fn content_id_normalizes_negative_zero_and_nan_deterministically() {
        let mut a = rich_model_asset();
        let mut b = rich_model_asset();
        a.meshes[0].vertices[0].position = [0.0, -0.0, f32::from_bits(0x7fc0_0001)];
        b.meshes[0].vertices[0].position = [-0.0, 0.0, f32::from_bits(0xffc0_0077)];
        a.textures[0].rgba_f32.as_mut().unwrap()[0] = [-0.0, f32::from_bits(0x7fc0_0002), 1.0, 0.0];
        b.textures[0].rgba_f32.as_mut().unwrap()[0] = [0.0, f32::from_bits(0xffc0_0099), 1.0, -0.0];
        assert_eq!(
            texture_payload_id(&a.textures[0]),
            texture_payload_id(&b.textures[0])
        );
        assert_eq!(model_asset_content_id(&a), model_asset_content_id(&b));
    }

    #[test]
    fn assets_insert_model_caches_precomputed_texture_payload_ids() {
        let mut assets = Assets::new();
        let model = rich_model_asset();
        let expected_tex_id = texture_payload_id(&model.textures[0]);
        let id = assets.insert_model(model);
        assert_eq!(assets.model_texture_ids(id), Some(&[expected_tex_id][..]));
        assets.remove_model(id);
        assert_eq!(assets.model_texture_ids(id), None);
    }
}
