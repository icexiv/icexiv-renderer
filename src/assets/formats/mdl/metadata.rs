//! MDL ElementId extraction powered by `icexiv_data::mdl::Mdl`.
use serde::Serialize;

/// MDL 的 ElementId 条目（32 字节）：武器/配件的特效绑点（avfx Binder 的
/// `BPID` 引用 `id`，如武器的 3=基部 / 4=中部 / 5=尖部），`translate`/`rotate`
/// 为父骨骼空间的本地偏移。
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MdlElementId {
    pub id: u32,
    pub parent_bone_name: u32,
    /// Resolved from `parent_bone_name` as a string-table byte offset.
    pub parent_bone: Option<String>,
    pub translate: [f32; 3],
    pub rotate: [f32; 3],
}

/// 读取 MDL 的 ElementId 表（委托 `icexiv_data::mdl::Mdl` 解析）。
pub fn mdl_element_ids_from_mdl_bytes(bytes: &[u8]) -> anyhow::Result<Vec<MdlElementId>> {
    let mdl = icexiv_data::mdl::Mdl::parse(bytes)
        .map_err(|err| anyhow::anyhow!("failed to parse MDL: {err}"))?;
    let mut out = Vec::with_capacity(mdl.element_id_count());
    for index in 0..mdl.element_id_count() {
        let eid = mdl
            .element_id(index)
            .map_err(|err| anyhow::anyhow!("failed to read MDL element id {index}: {err}"))?;
        let parent_bone = mdl
            .string(eid.parent_bone_string_offset)
            .ok()
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .filter(|name| !name.is_empty());
        out.push(MdlElementId {
            id: eid.id,
            parent_bone_name: eid.parent_bone_string_offset,
            parent_bone,
            translate: eid.translation,
            rotate: eid.rotation,
        });
    }
    Ok(out)
}
