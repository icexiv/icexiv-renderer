//! Runtime WGSL shader pack decoder and cache.
//!
//! `build.rs` deduplicates all 48 compiled WGSL shaders at the top-level
//! directive/declaration AST level, strips comments and redundant whitespace,
//! and compresses the shared pool with raw deflate (`shader_pack.bin`).
//!
//! At runtime the compressed bundle is inflated at most once into a shared
//! declaration pool, and individual shaders are assembled lazily on first use
//! and cached as `&'static str`.

use flate2::read::DeflateDecoder;
use std::io::Read;
use std::ops::Range;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/shader_pack.rs"));

static PACK_COMPRESSED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shader_pack.bin"));

struct ShaderPool {
    text: String,
    decls: Vec<Range<usize>>,
    recipes: Vec<Vec<u16>>,
}

static POOL: OnceLock<ShaderPool> = OnceLock::new();
static CACHE: [OnceLock<String>; SHADER_COUNT] = [const { OnceLock::new() }; SHADER_COUNT];

fn read_u32(bytes: &[u8], cursor: &mut usize) -> u32 {
    let chunk: [u8; 4] = bytes[*cursor..*cursor + 4].try_into().unwrap();
    *cursor += 4;
    u32::from_le_bytes(chunk)
}

fn read_u16(bytes: &[u8], cursor: &mut usize) -> u16 {
    let chunk: [u8; 2] = bytes[*cursor..*cursor + 2].try_into().unwrap();
    *cursor += 2;
    u16::from_le_bytes(chunk)
}

fn pool() -> &'static ShaderPool {
    POOL.get_or_init(|| {
        let mut raw = Vec::with_capacity(SHADER_PACK_UNCOMPRESSED_LEN);
        DeflateDecoder::new(PACK_COMPRESSED)
            .read_to_end(&mut raw)
            .expect("inflate embedded WGSL shader pack");

        let mut cursor = 0usize;
        let decl_count = read_u32(&raw, &mut cursor) as usize;
        let mut decl_lens = Vec::with_capacity(decl_count);
        let mut total_text_len = 0usize;
        for _ in 0..decl_count {
            let len = read_u32(&raw, &mut cursor) as usize;
            decl_lens.push(len);
            total_text_len += len;
        }
        let text = String::from_utf8(raw[cursor..cursor + total_text_len].to_vec())
            .expect("shader pack UTF-8");
        cursor += total_text_len;

        let mut decls = Vec::with_capacity(decl_count);
        let mut offset = 0usize;
        for len in decl_lens {
            decls.push(offset..offset + len);
            offset += len;
        }

        let shader_count = read_u32(&raw, &mut cursor) as usize;
        debug_assert_eq!(shader_count, SHADER_COUNT);
        let mut recipes = Vec::with_capacity(shader_count);
        for _ in 0..shader_count {
            let item_count = read_u16(&raw, &mut cursor) as usize;
            let mut items = Vec::with_capacity(item_count);
            for _ in 0..item_count {
                items.push(read_u16(&raw, &mut cursor));
            }
            recipes.push(items);
        }

        ShaderPool {
            text,
            decls,
            recipes,
        }
    })
}

pub(crate) fn get(id: usize) -> &'static str {
    CACHE[id]
        .get_or_init(|| {
            let p = pool();
            let recipe = &p.recipes[id];
            let capacity: usize = recipe
                .iter()
                .map(|&d| p.decls[usize::from(d)].len() + 1)
                .sum();
            let mut out = String::with_capacity(capacity);
            for (idx, &d) in recipe.iter().enumerate() {
                if idx > 0 {
                    out.push('\n');
                }
                let range = &p.decls[usize::from(d)];
                out.push_str(&p.text[range.start..range.end]);
            }
            out
        })
        .as_str()
}

pub(crate) fn decal_material_resolve() -> &'static str {
    get(ID_DECAL_MATERIAL_RESOLVE)
}
pub(crate) fn fur(msaa: bool) -> &'static str {
    get(if msaa { ID_FUR_4X } else { ID_FUR_1X })
}
pub(crate) fn lens(msaa: bool) -> &'static str {
    get(if msaa { ID_LENS_4X } else { ID_LENS_1X })
}
pub(crate) fn oit() -> &'static str {
    get(ID_OIT)
}
pub(crate) fn postprocess() -> &'static str {
    get(ID_POSTPROCESS)
}
pub(crate) fn refraction_depth() -> &'static str {
    get(ID_REFRACTION_DEPTH)
}
pub(crate) fn sky() -> &'static str {
    get(ID_SKY)
}
pub(crate) fn ssao() -> &'static str {
    get(ID_SSAO)
}
pub(crate) fn sss(msaa: bool) -> &'static str {
    get(if msaa { ID_SSS_4X } else { ID_SSS_1X })
}
pub(crate) fn vertical_fog() -> &'static str {
    get(ID_VERTICAL_FOG)
}
pub(crate) fn vfx() -> &'static str {
    get(ID_VFX)
}
pub(crate) fn vfx_decal(msaa: bool) -> &'static str {
    get(if msaa { ID_VFX_DECAL_4X } else { ID_VFX_DECAL_1X })
}

#[cfg(test)]
pub(crate) fn all_packed() -> Vec<(&'static str, &'static str)> {
    (0..SHADER_COUNT).map(|i| (SHADER_NAMES[i], get(i))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_48_packed_shaders_unpack_and_validate_with_naga() {
        assert_eq!(SHADER_COUNT, 48);
        let mut validator = wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        );
        for (name, source) in all_packed() {
            let module = wgpu::naga::front::wgsl::parse_str(source).unwrap_or_else(|err| {
                panic!("packed {name}: WGSL parse failed:\n{}", err.emit_to_string(source))
            });
            validator.validate(&module).unwrap_or_else(|err| {
                panic!(
                    "packed {name}: naga validation failed:\n{}",
                    err.emit_to_string(source)
                )
            });
        }
    }

    #[test]
    fn dump_packed_wgsl_when_requested() {
        let Ok(dir) = std::env::var("ICEXIV_DUMP_PACKED_WGSL_DIR") else {
            return;
        };
        let out = std::path::Path::new(&dir);
        std::fs::create_dir_all(out).unwrap();
        let mut materials = String::new();
        for (name, source) in all_packed() {
            std::fs::write(out.join(name), source).unwrap();
            if name.starts_with("model_") && name.ends_with(".wgsl") {
                materials.push_str(name);
                materials.push('\n');
            }
        }
        std::fs::write(out.join("materials.txt"), materials).unwrap();
    }
}
