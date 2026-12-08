//! Retail equipment slots store their model presence in EQDP. The selected
//! model race is the (excluded) ancestor endpoint of the wearer's PBD path.
use crate::assets::resource::AsyncResource;
use icexiv_data::{
    eqdp::{Eqdp, Slot},
    pbd::{Matrix, Pbd},
};
use std::collections::HashMap;

pub(super) const HUMAN_PBD: &str = "chara/xls/bonedeformer/human.pbd";

/// The sparse table can explicitly clear a slot even if an MDL is present.
/// Exported bundles predating EQDP may have only the selected MDL.
pub(super) async fn eqdp_model<R: AsyncResource + ?Sized>(
    source: &R,
    model_path: &str,
) -> anyhow::Result<Option<bool>> {
    let Some((root, file)) = model_path.split_once("/model/") else {
        return Ok(None);
    };
    let domain = if root.starts_with("chara/equipment/e") {
        "equipment"
    } else if root.starts_with("chara/accessory/a") {
        "accessory"
    } else {
        return Ok(None);
    };
    let Some((name, suffix)) = file.strip_suffix(".mdl").and_then(|s| s.split_once('_')) else {
        return Ok(None);
    };
    let Some(race) = name.strip_prefix('c').and_then(|s| s.get(..4)) else {
        return Ok(None);
    };
    let Some(set) = root
        .rsplit('/')
        .next()
        .and_then(|s| s.get(1..))
        .and_then(|s| s.parse().ok())
    else {
        return Ok(None);
    };
    let slot = match suffix {
        "met" | "ear" => Slot::First,
        "top" | "nek" => Slot::Second,
        "glv" | "wrs" => Slot::Third,
        "dwn" | "rir" => Slot::Fourth,
        "sho" | "ril" => Slot::Fifth,
        _ => return Ok(None),
    };
    let path = format!("chara/xls/charadb/{domain}deformerparameter/c{race}.eqdp");
    let Some(bytes) = source.read_optional(&path).await? else {
        return Ok(None);
    };
    let table = Eqdp::parse(&bytes)?;
    if set >= table.entry_count() {
        return Ok(None);
    }
    Ok(Some(table.entry(set)?.slot(slot).model()))
}

/// For C -> P -> A, the model-space map is D_C * D_P. A bone
/// absent on any edge has no authored product and uses the loader's fallback.
pub(super) fn matrices<'a>(
    table: Pbd<'a>,
    wearer: u16,
    model: u16,
) -> anyhow::Result<HashMap<&'a [u8], Matrix>> {
    let index = |id| -> anyhow::Result<_> {
        let Some(d) = table.find_deformer(id)? else {
            return Ok(None);
        };
        Ok(Some(table.connection(d.connection_index)?.deformer_index))
    };
    let (Some(child), Some(parent)) = (index(wearer)?, index(model)?) else {
        return Ok(HashMap::new());
    };
    let Some(path) = table.ancestor_path(child, parent, 2 + 2 * table.deformer_count())? else {
        return Ok(HashMap::new());
    };
    let mut product = HashMap::new();
    for (i, step) in path.enumerate() {
        let d = table.deformer(step?)?;
        let mut edge = HashMap::with_capacity(d.bone_count());
        for j in 0..d.bone_count() {
            let bone = d.bone(j)?;
            edge.insert(bone.name, bone.matrix);
        }
        if i == 0 {
            product = edge;
        } else {
            product.retain(|name, m| {
                if let Some(parent) = edge.get(name) {
                    *m = m.compose(*parent);
                    true
                } else {
                    false
                }
            });
        }
    }
    Ok(product)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::assets::{Resource, SqPackResource, SyncResource};

    use crate::assets::resource::MemoryResource;

    #[test]
    fn eqdp_clear_overrides_file_probe_but_missing_table_allows_legacy_bundles()
    -> anyhow::Result<()> {
        // One block containing set 0 and set 1. Set 1 has Body material only.
        let data: Vec<_> = [0x101u16, 2, 1, 0, 0, 4 | 32]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let resource = MemoryResource::new(HashMap::from([(
            "chara/xls/charadb/equipmentdeformerparameter/c0101.eqdp".into(),
            data,
        )]));
        let source = SyncResource::new(resource);
        let has = |path: &str| pollster::block_on(eqdp_model(&source, path));
        assert_eq!(
            has("chara/equipment/e0001/model/c0101e0001_top.mdl")?,
            Some(false)
        );
        assert_eq!(
            has("chara/equipment/e0001/model/c0101e0001_glv.mdl")?,
            Some(true)
        );
        assert_eq!(has("chara/accessory/a0001/model/c0101a0001_ear.mdl")?, None);
        Ok(())
    }

    #[test]
    #[ignore = "requires XIV_GAME_DIR with human.pbd"]
    fn retail_prebone_geometry_matches_row_major_resource_points() -> anyhow::Result<()> {
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let bytes = game.read(HUMAN_PBD)?;
        let table = Pbd::parse(&bytes)?;
        // Independent row-major dot products at one source-space arm point.
        // Both female chains compose c0201 before the final wearer edge.
        for (wearer, expected) in [
            (1101, [0.00749489, 0.42217196, 0.05363662]),
            (901, [0.08270858, 1.09231173, 0.17432610]),
            (701, [0.22350130, 0.97187794, 0.06098779]),
            (1301, [0.21748523, 0.96423847, 0.07197562]),
            (1401, [0.23014193, 0.94914567, 0.02676052]),
            (1801, [0.24215579, 0.98601152, 0.02812410]),
        ] {
            let product = matrices(table, wearer, 101)?;
            let m = product[b"j_ude_a_l".as_slice()].column_major_4x4();
            let p = glam::Mat4::from_cols_array(&m).transform_point3(glam::vec3(0.25, 1., 0.05));
            assert!(p.abs_diff_eq(expected.into(), 1e-5), "c{wearer:04}: {p}");
        }
        assert!(matrices(table, 101, 1101)?.is_empty());
        Ok(())
    }
}
