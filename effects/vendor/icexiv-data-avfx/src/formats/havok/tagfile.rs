//! Bounds-checked reader for the FFXIV-embedded Havok binary tagfile (v3).
//!
//! This is an independent implementation: it parses the on-disk type table,
//! item/object stream and references into an arena. It deliberately does not
//! use `panic!` for malformed input; every read returns an error with the byte
//! offset where it failed.

use std::fmt;

pub const TAGFILE_MAGIC: u32 = 0xCAB0_0D1E;
const TAGFILE_MAGIC2: u32 = 0xD011_FACE;
const MAX_DEPTH: usize = 64;
const MAX_OBJECTS: usize = 4_000_000;
const MAX_ARRAY: usize = 16_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagfileError {
    pub offset: usize,
    pub message: String,
}

impl TagfileError {
    pub(crate) fn new(offset: usize, message: impl Into<String>) -> Self {
        Self {
            offset,
            message: message.into(),
        }
    }
}

impl fmt::Display for TagfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Havok at {:#x}: {}", self.offset, self.message)
    }
}

impl std::error::Error for TagfileError {}

type Result<T> = std::result::Result<T, TagfileError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValueType(u32);

impl ValueType {
    pub const BYTE: Self = Self(1);
    pub const INT: Self = Self(2);
    pub const REAL: Self = Self(3);
    pub const VEC4: Self = Self(4);
    pub const VEC8: Self = Self(5);
    pub const VEC12: Self = Self(6);
    pub const VEC16: Self = Self(7);
    pub const OBJECT: Self = Self(8);
    pub const STRUCT: Self = Self(9);
    pub const STRING: Self = Self(10);
    pub const ARRAY: u32 = 0x10;
    pub const TUPLE: u32 = 0x20;

    fn base(self) -> u32 {
        self.0 & 0x0f
    }
    fn is_array(self) -> bool {
        self.0 & Self::ARRAY != 0
    }
    fn is_tuple(self) -> bool {
        self.0 & Self::TUPLE != 0
    }
    fn vec_len(self) -> usize {
        match self.base() {
            4 => 4,
            5 => 8,
            6 => 12,
            7 => 16,
            _ => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub ty: ValueType,
    pub class_name: Option<String>,
    pub tuple_size: u32,
}

#[derive(Clone, Debug)]
pub struct Type {
    pub name: String,
    pub parent: Option<usize>,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug)]
pub enum Value {
    Int(i32),
    Real(f32),
    String(String),
    Vec(Vec<f32>),
    Bytes(Vec<u8>),
    Ints(Vec<i32>),
    Reals(Vec<f32>),
    Strings(Vec<String>),
    Vectors(Vec<Vec<f32>>),
    Object(usize),
    Objects(Vec<usize>),
    Ref(usize),
    Refs(Vec<usize>),
}

#[derive(Clone, Debug)]
pub struct Object {
    pub type_id: usize,
    pub values: Vec<Option<Value>>,
}

pub struct Tagfile {
    pub types: Vec<Type>,
    pub objects: Vec<Object>,
    pub root: usize,
    remembered_objects: Vec<usize>,
}

impl Tagfile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut parser = Parser {
            reader: Reader::new(bytes),
            types: vec![Type {
                name: "object".to_owned(),
                parent: None,
                members: Vec::new(),
            }],
            objects: vec![Object {
                type_id: 0,
                values: Vec::new(),
            }],
            remembered_objects: Vec::new(),
            strings: vec!["string".to_owned(), String::new()],
            version: None,
        };
        parser.run()?;
        // Havok remembers the file-info placeholder first, then the root object.
        // Tagfiles without file info (not produced by FFXIV) put the root first.
        let root = if parser.version.is_some() {
            parser.remembered_objects.get(1)
        } else {
            parser.remembered_objects.first()
        }
        .copied()
        .ok_or_else(|| TagfileError::new(0, "tagfile has no root object"))?;
        let mut tagfile = Self {
            types: parser.types,
            objects: parser.objects,
            root,
            remembered_objects: parser.remembered_objects,
        };
        tagfile.resolve_all()?;
        Ok(tagfile)
    }

    pub fn object(&self, id: usize) -> Option<&Object> {
        self.objects.get(id)
    }

    pub fn field(&self, object: usize, name: &str) -> Option<&Value> {
        let object = self.objects.get(object)?;
        let members = self.flattened_members(object.type_id).ok()?;
        let index = members.iter().position(|member| member.name == name)?;
        object.values.get(index)?.as_ref()
    }

    pub fn int(&self, object: usize, name: &str) -> Option<i32> {
        match self.field(object, name)? {
            Value::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub fn real(&self, object: usize, name: &str) -> Option<f32> {
        match self.field(object, name)? {
            Value::Real(value) => Some(*value),
            _ => None,
        }
    }

    pub fn string(&self, object: usize, name: &str) -> Option<&str> {
        match self.field(object, name)? {
            Value::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn bytes(&self, object: usize, name: &str) -> Option<&[u8]> {
        match self.field(object, name)? {
            Value::Bytes(value) => Some(value),
            _ => None,
        }
    }

    pub fn ints(&self, object: usize, name: &str) -> Option<&[i32]> {
        match self.field(object, name)? {
            Value::Ints(value) => Some(value),
            _ => None,
        }
    }

    pub fn vectors(&self, object: usize, name: &str) -> Option<&[Vec<f32>]> {
        match self.field(object, name)? {
            Value::Vectors(value) => Some(value),
            _ => None,
        }
    }

    pub fn objects(&self, object: usize, name: &str) -> Option<&[usize]> {
        match self.field(object, name)? {
            Value::Objects(value) => Some(value),
            _ => None,
        }
    }

    pub fn object_value(&self, object: usize, name: &str) -> Option<usize> {
        match self.field(object, name)? {
            Value::Object(value) => Some(*value),
            _ => None,
        }
    }

    pub fn type_name(&self, object: usize) -> Option<&str> {
        let object = self.objects.get(object)?;
        self.types.get(object.type_id).map(|ty| ty.name.as_str())
    }

    /// Finds the `hkaAnimationContainer` named variant on the tagfile root.
    pub fn animation_container(&self) -> Result<usize> {
        let variants = self
            .objects(self.root, "namedVariants")
            .ok_or_else(|| TagfileError::new(0, "root has no namedVariants"))?;
        for &variant in variants {
            if self.string(variant, "className") == Some("hkaAnimationContainer") {
                return self
                    .object_value(variant, "variant")
                    .ok_or_else(|| TagfileError::new(0, "namedVariant has no variant object"));
            }
        }
        Err(TagfileError::new(
            0,
            "hkaAnimationContainer variant not found",
        ))
    }

    fn flattened_members(&self, type_id: usize) -> Result<Vec<Member>> {
        let mut chain = Vec::new();
        let mut current = Some(type_id);
        while let Some(id) = current {
            if chain.len() >= MAX_DEPTH {
                return Err(TagfileError::new(0, "type inheritance is too deep"));
            }
            if chain.contains(&id) {
                return Err(TagfileError::new(0, "type inheritance cycle"));
            }
            let ty = self
                .types
                .get(id)
                .ok_or_else(|| TagfileError::new(0, format!("type {id} out of range")))?;
            chain.push(id);
            current = ty.parent;
        }
        let mut members = Vec::new();
        for id in chain.into_iter().rev() {
            if let Some(ty) = self.types.get(id) {
                members.extend(ty.members.clone());
            }
        }
        Ok(members)
    }

    fn resolve_all(&mut self) -> Result<()> {
        let remembered = std::mem::take(&mut self.remembered_objects);
        for object in &mut self.objects {
            for value in object.values.iter_mut().flatten() {
                resolve_value(value, &remembered)?;
            }
        }
        self.remembered_objects = remembered;
        Ok(())
    }
}

fn resolve_value(value: &mut Value, remembered_objects: &[usize]) -> Result<()> {
    let resolve_ref = |index: usize| -> Result<usize> {
        remembered_objects
            .get(index)
            .copied()
            .ok_or_else(|| TagfileError::new(0, format!("object reference {index} out of range")))
    };
    match value {
        Value::Ref(index) => {
            *value = Value::Object(resolve_ref(*index)?);
        }
        Value::Refs(indexes) => {
            let mut objects = Vec::with_capacity(indexes.len());
            for index in indexes.iter().copied() {
                objects.push(resolve_ref(index)?);
            }
            *value = Value::Objects(objects);
        }
        Value::Bytes(_)
        | Value::Ints(_)
        | Value::Reals(_)
        | Value::Vectors(_)
        | Value::Strings(_)
        | Value::Objects(_)
        | Value::Object(_)
        | Value::Int(_)
        | Value::Real(_)
        | Value::String(_)
        | Value::Vec(_) => {}
    }
    Ok(())
}

struct Parser<'a> {
    reader: Reader<'a>,
    types: Vec<Type>,
    objects: Vec<Object>,
    remembered_objects: Vec<usize>,
    strings: Vec<String>,
    version: Option<u8>,
}

impl Parser<'_> {
    fn run(&mut self) -> Result<()> {
        let magic1 = self.reader.u32()?;
        let magic2 = self.reader.u32()?;
        if magic1 != TAGFILE_MAGIC || magic2 != TAGFILE_MAGIC2 {
            return Err(TagfileError::new(0, "bad binary tagfile magic"));
        }
        loop {
            let tag = self.reader.packed_int()?;
            match tag {
                1 => {
                    let version = self.reader.packed_int()?;
                    if version != 3 {
                        return Err(TagfileError::new(
                            self.reader.pos,
                            format!("unsupported tagfile version {version}"),
                        ));
                    }
                    self.version = Some(version as u8);
                    self.remembered_objects.push(0);
                }
                2 => self.read_type()?,
                4 => self.read_object_remember()?,
                7 => return Ok(()),
                other => {
                    return Err(TagfileError::new(
                        self.reader.pos,
                        format!("unsupported tagfile tag {other}"),
                    ));
                }
            }
        }
    }

    fn read_type(&mut self) -> Result<()> {
        let name = self.read_string()?;
        let _type_version = self.reader.packed_int()?;
        let parent = self.reader.packed_int()?;
        let parent = if parent <= 0 {
            None
        } else {
            Some(parent as usize)
        };
        if let Some(parent) = parent
            && parent >= self.types.len()
        {
            return Err(TagfileError::new(
                self.reader.pos,
                format!("type parent {parent} out of range"),
            ));
        }
        let member_count = self.reader.count(MAX_ARRAY)?;
        let mut members = Vec::with_capacity(member_count);
        for _ in 0..member_count {
            let member_name = self.read_string()?;
            let ty = ValueType(self.reader.packed_int()? as u32);
            let tuple_size = if ty.is_tuple() {
                self.reader.packed_int()? as u32
            } else {
                0
            };
            let class_name = if matches!(ty.base(), 8 | 9) {
                Some(self.read_string()?)
            } else {
                None
            };
            members.push(Member {
                name: member_name,
                ty,
                class_name,
                tuple_size,
            });
        }
        self.types.push(Type {
            name,
            parent,
            members,
        });
        Ok(())
    }

    fn read_object_remember(&mut self) -> Result<()> {
        let object = self.read_object()?;
        if self.objects.len() >= MAX_OBJECTS {
            return Err(TagfileError::new(
                self.reader.pos,
                "object count exceeds limit",
            ));
        }
        let id = self.objects.len();
        self.objects.push(object);
        self.remembered_objects.push(id);
        Ok(())
    }

    fn read_object(&mut self) -> Result<Object> {
        let type_id = self.reader.packed_int()? as usize;
        let members = self.flattened_type_members(type_id)?;
        let present = self.reader.bits(members.len())?;
        let mut values = vec![None; members.len()];
        for (index, member) in members.iter().enumerate() {
            if present[index] {
                values[index] = Some(self.read_member(member)?);
            }
        }
        Ok(Object { type_id, values })
    }

    fn read_struct_object(&mut self, class_name: &str) -> Result<Object> {
        let type_id = self.find_type(class_name)?;
        let members = self.flattened_type_members(type_id)?;
        let present = self.reader.bits(members.len())?;
        let mut values = vec![None; members.len()];
        for (index, member) in members.iter().enumerate() {
            if present[index] {
                values[index] = Some(self.read_member(member)?);
            }
        }
        Ok(Object { type_id, values })
    }

    fn read_member(&mut self, member: &Member) -> Result<Value> {
        if member.ty.is_tuple() {
            return Err(TagfileError::new(
                self.reader.pos,
                format!("tuple member {} is unsupported", member.name),
            ));
        }
        if member.ty.is_array() {
            let len = self.reader.count(MAX_ARRAY)?;
            return self.read_array(member, len);
        }
        match member.ty.base() {
            1 => Ok(Value::Int(self.reader.u8()? as i32)),
            2 => Ok(Value::Int(self.reader.packed_int()?)),
            3 => Ok(Value::Real(self.reader.f32()?)),
            8 => Ok(Value::Ref(self.reader.packed_int()? as usize)),
            9 => {
                let class_name = member.class_name.as_deref().ok_or_else(|| {
                    TagfileError::new(self.reader.pos, "struct member has no class name")
                })?;
                let object = self.read_struct_object(class_name)?;
                let id = self.objects.len();
                self.objects.push(object);
                Ok(Value::Object(id))
            }
            4..=7 => {
                let mut values = Vec::with_capacity(member.ty.vec_len());
                for _ in 0..member.ty.vec_len() {
                    values.push(self.reader.f32()?);
                }
                Ok(Value::Vec(values))
            }
            10 => Ok(Value::String(self.read_string()?)),
            other => Err(TagfileError::new(
                self.reader.pos,
                format!("unsupported scalar type {other}"),
            )),
        }
    }

    fn read_array(&mut self, member: &Member, len: usize) -> Result<Value> {
        match member.ty.base() {
            1 => Ok(Value::Bytes(self.reader.take(len)?.to_vec())),
            2 => {
                if self.version.unwrap_or(0) >= 3 {
                    let _ = self.reader.packed_int()?;
                }
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.reader.packed_int()?);
                }
                Ok(Value::Ints(values))
            }
            3 => {
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.reader.f32()?);
                }
                Ok(Value::Reals(values))
            }
            4..=7 => {
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    let mut vector = Vec::with_capacity(member.ty.vec_len());
                    for _ in 0..member.ty.vec_len() {
                        vector.push(self.reader.f32()?);
                    }
                    values.push(vector);
                }
                Ok(Value::Vectors(values))
            }
            8 => {
                let mut refs = Vec::with_capacity(len);
                for _ in 0..len {
                    refs.push(self.reader.packed_int()? as usize);
                }
                Ok(Value::Refs(refs))
            }
            9 => {
                let class_name = member.class_name.as_deref().ok_or_else(|| {
                    TagfileError::new(self.reader.pos, "struct array has no class name")
                })?;
                self.read_struct_array(class_name, len)
            }
            10 => {
                let mut values = Vec::with_capacity(len);
                for _ in 0..len {
                    values.push(self.read_string()?);
                }
                Ok(Value::Strings(values))
            }
            other => Err(TagfileError::new(
                self.reader.pos,
                format!("unsupported array base type {other}"),
            )),
        }
    }

    fn read_struct_array(&mut self, class_name: &str, len: usize) -> Result<Value> {
        let type_id = self.find_type(class_name)?;
        let members = self.flattened_type_members(type_id)?;
        let present = self.reader.bits(members.len())?;
        let mut ids = Vec::with_capacity(len);
        for _ in 0..len {
            let id = self.objects.len();
            self.objects.push(Object {
                type_id,
                values: vec![None; members.len()],
            });
            ids.push(id);
        }
        for (index, member) in members.iter().enumerate() {
            if !present[index] {
                continue;
            }
            if member.ty.is_tuple() {
                return Err(TagfileError::new(
                    self.reader.pos,
                    format!("struct array member {} is a tuple", member.name),
                ));
            }
            let value = self.read_array(member, len)?;
            match value {
                Value::Ints(values) => {
                    for (id, value) in ids.iter().copied().zip(values) {
                        self.objects[id].values[index] = Some(Value::Int(value));
                    }
                }
                Value::Reals(values) => {
                    for (id, value) in ids.iter().copied().zip(values) {
                        self.objects[id].values[index] = Some(Value::Real(value));
                    }
                }
                Value::Bytes(values) => {
                    for (id, value) in ids.iter().copied().zip(values) {
                        self.objects[id].values[index] = Some(Value::Int(value as i32));
                    }
                }
                Value::Vectors(values) => {
                    for (id, value) in ids.iter().copied().zip(values) {
                        self.objects[id].values[index] = Some(Value::Vec(value));
                    }
                }
                Value::Strings(values) => {
                    for (id, value) in ids.iter().copied().zip(values) {
                        self.objects[id].values[index] = Some(Value::String(value));
                    }
                }
                Value::Objects(values) => {
                    for (id, value) in ids.iter().copied().zip(values) {
                        self.objects[id].values[index] = Some(Value::Object(value));
                    }
                }
                Value::Refs(values) => {
                    for (id, value) in ids.iter().copied().zip(values) {
                        self.objects[id].values[index] = Some(Value::Ref(value));
                    }
                }
                _ => {
                    return Err(TagfileError::new(
                        self.reader.pos,
                        "nested struct array member is unsupported",
                    ));
                }
            }
        }
        Ok(Value::Objects(ids))
    }

    fn flattened_type_members(&self, type_id: usize) -> Result<Vec<Member>> {
        let mut chain = Vec::new();
        let mut current = Some(type_id);
        while let Some(id) = current {
            if chain.len() >= MAX_DEPTH || chain.contains(&id) {
                return Err(TagfileError::new(0, "invalid type inheritance"));
            }
            let ty = self
                .types
                .get(id)
                .ok_or_else(|| TagfileError::new(0, format!("type {id} out of range")))?;
            chain.push(id);
            current = ty.parent;
        }
        let mut members = Vec::new();
        for id in chain.into_iter().rev() {
            if let Some(ty) = self.types.get(id) {
                members.extend(ty.members.clone());
            }
        }
        Ok(members)
    }

    fn find_type(&self, class_name: &str) -> Result<usize> {
        self.types
            .iter()
            .position(|ty| ty.name == class_name)
            .ok_or_else(|| {
                TagfileError::new(self.reader.pos, format!("type {class_name} not found"))
            })
    }

    fn read_string(&mut self) -> Result<String> {
        let len = self.reader.packed_int()?;
        if len < 0 {
            return self
                .strings
                .get((-len) as usize)
                .cloned()
                .ok_or_else(|| TagfileError::new(self.reader.pos, "string backref out of range"));
        }
        let bytes = self.reader.take(len as usize)?;
        let value = std::str::from_utf8(bytes)
            .map_err(|_| TagfileError::new(self.reader.pos, "string is not UTF-8"))?
            .to_owned();
        self.strings.push(value.clone());
        Ok(value)
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn u8(&mut self) -> Result<u8> {
        let value = *self
            .data
            .get(self.pos)
            .ok_or_else(|| TagfileError::new(self.pos, "unexpected end of file"))?;
        self.pos += 1;
        Ok(value)
    }

    fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn f32(&mut self) -> Result<f32> {
        let bytes = self.take(4)?;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| TagfileError::new(self.pos, "read length overflow"))?;
        let bytes = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| TagfileError::new(self.pos, format!("read {len} bytes past end")))?;
        self.pos = end;
        Ok(bytes)
    }

    fn count(&mut self, max: usize) -> Result<usize> {
        let value = self.packed_int()?;
        if value < 0 || value as usize > max {
            return Err(TagfileError::new(
                self.pos,
                format!("invalid count {value}"),
            ));
        }
        Ok(value as usize)
    }

    fn bits(&mut self, count: usize) -> Result<Vec<bool>> {
        let bytes = self.take(count.div_ceil(8))?;
        let mut bits = Vec::with_capacity(count);
        for byte in bytes {
            for bit in 0..8 {
                if bits.len() == count {
                    break;
                }
                bits.push((byte & (1 << bit)) != 0);
            }
        }
        Ok(bits)
    }

    fn packed_int(&mut self) -> Result<i32> {
        let first = self.u8()?;
        let negative = first & 1 != 0;
        let mut value = u32::from(first & 0x7f) >> 1;
        let mut byte = first;
        let mut shift = 6u32;
        while byte & 0x80 != 0 {
            if shift >= 32 {
                return Err(TagfileError::new(self.pos, "packed integer overflow"));
            }
            byte = self.u8()?;
            value |= u32::from(byte & 0x7f) << shift;
            shift += 7;
        }
        let value = value as i32;
        Ok(if negative { -value } else { value })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(value: i32) -> Vec<u8> {
        let negative = value < 0;
        let mut magnitude = value.unsigned_abs();
        let mut first = ((magnitude & 0x3f) as u8) << 1 | u8::from(negative);
        magnitude >>= 6;
        if magnitude != 0 {
            first |= 0x80;
        }
        let mut out = vec![first];
        while magnitude != 0 {
            let mut byte = (magnitude & 0x7f) as u8;
            magnitude >>= 7;
            if magnitude != 0 {
                byte |= 0x80;
            }
            out.push(byte);
        }
        out
    }

    fn string(value: &str) -> Vec<u8> {
        let mut out = packed(value.len() as i32);
        out.extend_from_slice(value.as_bytes());
        out
    }

    fn bits(flags: &[bool]) -> Vec<u8> {
        let mut out = vec![0u8; flags.len().div_ceil(8)];
        for (index, flag) in flags.iter().enumerate() {
            if *flag {
                out[index / 8] |= 1 << (index % 8);
            }
        }
        out
    }

    fn type_record(name: &str, parent: i32, members: &[(&str, i32, Option<&str>)]) -> Vec<u8> {
        let mut out = string(name);
        out.extend(packed(1)); // type version
        out.extend(packed(parent));
        out.extend(packed(members.len() as i32));
        for (member_name, ty, class_name) in members {
            out.extend(string(member_name));
            out.extend(packed(*ty));
            if let Some(class_name) = class_name {
                out.extend(string(class_name));
            }
        }
        out
    }

    fn minimal_root() -> Vec<u8> {
        minimal_root_with_object_type(1)
    }

    fn minimal_root_with_object_type(object_type: i32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&TAGFILE_MAGIC.to_le_bytes());
        out.extend_from_slice(&TAGFILE_MAGIC2.to_le_bytes());
        out.extend(packed(1)); // file info
        out.extend(packed(3)); // version
        out.extend(packed(2)); // type
        out.extend(type_record("TestRoot", 0, &[("value", 2, None)]));
        out.extend(packed(4)); // object remember
        out.extend(packed(object_type));
        out.extend(bits(&[true]));
        out.extend(packed(42));
        out.extend(packed(7)); // file end
        out
    }

    fn named_variant_root() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&TAGFILE_MAGIC.to_le_bytes());
        out.extend_from_slice(&TAGFILE_MAGIC2.to_le_bytes());
        out.extend(packed(1));
        out.extend(packed(3));
        out.extend(packed(2));
        out.extend(type_record(
            "hkRootLevelContainer",
            0,
            &[(
                "namedVariants",
                0x19,
                Some("hkRootLevelContainerNamedVariant"),
            )],
        ));
        out.extend(packed(2));
        out.extend(type_record(
            "hkRootLevelContainerNamedVariant",
            0,
            &[("className", 10, None), ("variant", 8, Some("TestVariant"))],
        ));
        out.extend(packed(2));
        out.extend(type_record("TestVariant", 0, &[("name", 10, None)]));

        // Root object: namedVariants is an array of structs (column-wise).
        out.extend(packed(4));
        out.extend(packed(1));
        out.extend(bits(&[true]));
        out.extend(packed(1)); // array length
        out.extend(bits(&[true, true]));
        out.extend(string("hkaAnimationContainer"));
        out.extend(packed(2)); // remembered object index of the variant

        out.extend(packed(4));
        out.extend(packed(3));
        out.extend(bits(&[true]));
        out.extend(string("x"));
        out.extend(packed(7));
        out
    }

    #[test]
    fn packed_integers_round_trip() {
        for value in [
            0,
            1,
            -1,
            42,
            -42,
            127,
            128,
            -128,
            16383,
            16384,
            -100_000,
            i32::MAX,
            i32::MIN + 1,
        ] {
            let bytes = packed(value);
            let mut reader = Reader::new(&bytes);
            assert_eq!(reader.packed_int().unwrap(), value, "{bytes:?}");
            assert_eq!(reader.pos, bytes.len());
        }
    }

    #[test]
    fn minimal_root_object_parses() {
        let tagfile = Tagfile::parse(&minimal_root()).expect("parse");
        assert_eq!(tagfile.root, 1);
        assert_eq!(tagfile.type_name(1), Some("TestRoot"));
        assert_eq!(tagfile.int(1, "value"), Some(42));
    }

    #[test]
    fn named_variant_and_struct_array_are_resolved() {
        let tagfile = Tagfile::parse(&named_variant_root()).expect("parse");
        let container = tagfile.animation_container().expect("container");
        assert_eq!(tagfile.type_name(container), Some("TestVariant"));
        assert_eq!(tagfile.string(container, "name"), Some("x"));
    }

    #[test]
    fn invalid_and_truncated_files_error_without_panicking() {
        for bytes in [vec![], TAGFILE_MAGIC.to_le_bytes().to_vec(), {
            let mut bytes = TAGFILE_MAGIC.to_le_bytes().to_vec();
            bytes.extend_from_slice(&TAGFILE_MAGIC2.to_le_bytes());
            bytes
        }] {
            assert!(Tagfile::parse(&bytes).is_err(), "{bytes:?}");
        }

        for source in [minimal_root(), named_variant_root()] {
            for len in 0..source.len() {
                let prefix = &source[..len];
                assert!(
                    Tagfile::parse(prefix).is_err(),
                    "prefix of {len} bytes unexpectedly parsed"
                );
            }
        }
    }

    #[test]
    fn unsupported_versions_and_tags_are_rejected() {
        for (bytes, message) in [
            (
                {
                    let mut bytes = TAGFILE_MAGIC.to_le_bytes().to_vec();
                    bytes.extend_from_slice(&TAGFILE_MAGIC2.to_le_bytes());
                    bytes.extend(packed(1));
                    bytes.extend(packed(2));
                    bytes
                },
                "unsupported tagfile version 2",
            ),
            (
                {
                    let mut bytes = TAGFILE_MAGIC.to_le_bytes().to_vec();
                    bytes.extend_from_slice(&TAGFILE_MAGIC2.to_le_bytes());
                    bytes.extend(packed(1));
                    bytes.extend(packed(3));
                    bytes.extend(packed(6));
                    bytes
                },
                "unsupported tagfile tag 6",
            ),
        ] {
            match Tagfile::parse(&bytes) {
                Err(error) => assert!(error.message.contains(message), "{error}"),
                Ok(_) => panic!("expected {message}"),
            }
        }
    }

    #[test]
    fn bad_type_and_object_references_are_rejected() {
        assert!(Tagfile::parse(&minimal_root_with_object_type(9)).is_err());

        let mut bytes = TAGFILE_MAGIC.to_le_bytes().to_vec();
        bytes.extend_from_slice(&TAGFILE_MAGIC2.to_le_bytes());
        bytes.extend(packed(1));
        bytes.extend(packed(3));
        bytes.extend(packed(2));
        bytes.extend(type_record("BadParent", 9, &[]));
        bytes.extend(packed(7));
        assert!(Tagfile::parse(&bytes).is_err());
    }
}
