//! Retail equipment slots store their model presence in EQDP. The selected
//! model race is the (excluded) ancestor endpoint of the wearer's PBD path.
//!
//! When an equipment slot uses an extended EPBD deformer selector (e.g.
//! Hrothgar / Viera headgear on `c1501` / `c1601` / `c1701` / `c1801`),
//! [`resolve_chain`] queries the matching embedded PBD inside the `EPBD`
//! PACK extension before falling back to the main `human.pbd` table.
//! Bones missing from any edge along the chain inherit the nearest ancestor
//! bone present on that edge in the source skeleton before falling back to
//! bind-pose rest deltas.
use crate::assets::{ModelSkeleton, resource::AsyncResource};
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

/// Ordered PBD deformer edges along a `wearer -> ... -> model` ancestry path
/// (`[wearer_edge, ..., immediate_child_of_model]`).
#[derive(Clone, Debug, Default)]
pub(super) struct PbdDeformChain<'a> {
    edges: Vec<HashMap<&'a [u8], Matrix>>,
    #[cfg(test)]
    used_epbd: bool,
}

impl<'a> PbdDeformChain<'a> {
    pub(super) fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    #[cfg(test)]
    pub(super) fn used_epbd(&self) -> bool {
        self.used_epbd
    }

    /// Resolve a bone's composed affine matrix `D_C * D_P * ...` along the chain.
    ///
    /// If a bone is absent on an edge (for example `j_kami_a`/`j_kami_b` on
    /// `c0201 -> c0101`, `n_sippo_a..e` on `c1401`/`c1801`/`c1201`, or
    /// `n_hara_noanim_trans`), walk up `source_skeleton`'s parent chain to
    /// inherit the nearest ancestor bone present on that edge.
    pub(super) fn matrix_for_bone(
        &self,
        name: &str,
        source_skeleton: Option<&ModelSkeleton>,
    ) -> Option<Matrix> {
        if self.edges.is_empty() {
            return None;
        }
        let mut product: Option<Matrix> = None;
        for edge in &self.edges {
            let matrix = lookup_edge_with_ancestor_fallback(edge, name, source_skeleton)?;
            product = Some(match product {
                None => matrix,
                Some(acc) => acc.compose(matrix),
            });
        }
        product
    }
}

fn lookup_edge_with_ancestor_fallback(
    edge: &HashMap<&[u8], Matrix>,
    name: &str,
    source_skeleton: Option<&ModelSkeleton>,
) -> Option<Matrix> {
    if let Some(&matrix) = edge.get(name.as_bytes()) {
        return Some(matrix);
    }
    let skeleton = source_skeleton?;
    let mut current = skeleton.bone_index(name)?;
    loop {
        let parent = skeleton.parent_indices[current];
        if parent < 0 {
            return None;
        }
        current = parent as usize;
        if let Some(&matrix) = edge.get(skeleton.bone_names[current].as_bytes()) {
            return Some(matrix);
        }
    }
}

fn collect_pbd_edges<'a>(
    table: Pbd<'a>,
    descendant_id: u16,
    ancestor_id: u16,
) -> anyhow::Result<Vec<HashMap<&'a [u8], Matrix>>> {
    let index = |id| -> anyhow::Result<_> {
        let Some(d) = table.find_deformer(id)? else {
            return Ok(None);
        };
        Ok(Some(table.connection(d.connection_index)?.deformer_index))
    };
    let (Some(child), Some(parent)) = (index(descendant_id)?, index(ancestor_id)?) else {
        return Ok(Vec::new());
    };
    let Some(path) = table.ancestor_path(child, parent, 2 + 2 * table.deformer_count())? else {
        return Ok(Vec::new());
    };
    let mut edges = Vec::new();
    for step in path {
        let d = table.deformer(step?)?;
        let mut edge = HashMap::with_capacity(d.bone_count());
        for j in 0..d.bone_count() {
            let bone = d.bone(j)?;
            edge.insert(bone.name, bone.matrix);
        }
        edges.push(edge);
    }
    Ok(edges)
}

/// Resolve the ordered PBD edge chain from `wearer` to `model`.
///
/// When `epbd_selector` is `Some(sel)` (non-zero) and `table` carries an
/// `EPBD` PACK extension with a matching `(wearer, model)` or
/// `(wearer, direct_parent)` entry containing `sel`, use that entry's embedded
/// PBD (`sel -> ... -> model`). Otherwise fall back to the main PBD tree.
pub(super) fn resolve_chain<'a>(
    table: Pbd<'a>,
    wearer: u16,
    model: u16,
    epbd_selector: Option<u16>,
) -> anyhow::Result<PbdDeformChain<'a>> {
    if let Some(selector) = epbd_selector.filter(|&s| s != 0)
        && let Some(ext) = table.extension()
    {
        let budget = ext.entry_count().max(1);
        let direct_parent = table
            .find_deformer(wearer)?
            .and_then(|d| table.connection(d.connection_index).ok())
            .and_then(|c| c.parent)
            .and_then(|p| table.connection(p).ok())
            .and_then(|c| table.deformer_id(c.deformer_index).ok());

        let mut candidate = ext.find_entry(u32::from(wearer), u32::from(model), budget)?;
        if candidate.is_none()
            && let Some(dp) = direct_parent
            && dp != model
        {
            candidate = ext.find_entry(u32::from(wearer), u32::from(dp), budget)?;
        }
        if let Some(entry) = candidate
            && entry.local_skeleton_ids().any(|id| id == selector)
        {
            let embedded = entry.pbd()?;
            let edges = collect_pbd_edges(embedded, selector, model)?;
            if !edges.is_empty() {
                return Ok(PbdDeformChain {
                    edges,
                    #[cfg(test)]
                    used_epbd: true,
                });
            }
        }
    }
    let edges = collect_pbd_edges(table, wearer, model)?;
    Ok(PbdDeformChain {
        edges,
        #[cfg(test)]
        used_epbd: false,
    })
}

/// Choose the default EPBD local selector for an equipment mesh path.
///
/// Retail `human.pbd` EPBD entries (`1501->901`, `1601->201`, `1701->101`,
/// `1801->201`) author head/face/ear/hair bone overrides for borrowed headgear
/// (`_met.mdl`) while keeping all body/limb bones identical to the main table.
pub(super) fn epbd_selector_for_mesh(model_path: &str) -> Option<u16> {
    let mdl = model_path.split('#').next().unwrap_or(model_path);
    (mdl.starts_with("chara/equipment/") && mdl.ends_with("_met.mdl")).then_some(1)
}

/// For C -> P -> A, the model-space map is D_C * D_P. A bone
/// absent on any edge is omitted from this exact-match map; callers with a
/// source skeleton should use [`resolve_chain`] + [`PbdDeformChain::matrix_for_bone`]
/// for ancestor-bone inheritance.
#[cfg(test)]
pub(super) fn matrices<'a>(
    table: Pbd<'a>,
    wearer: u16,
    model: u16,
) -> anyhow::Result<HashMap<&'a [u8], Matrix>> {
    matrices_with_selector(table, wearer, model, None)
}

#[cfg(test)]
pub(super) fn matrices_with_selector<'a>(
    table: Pbd<'a>,
    wearer: u16,
    model: u16,
    epbd_selector: Option<u16>,
) -> anyhow::Result<HashMap<&'a [u8], Matrix>> {
    let chain = resolve_chain(table, wearer, model, epbd_selector)?;
    let mut iter = chain.edges.into_iter();
    let Some(mut product) = iter.next() else {
        return Ok(HashMap::new());
    };
    for edge in iter {
        product.retain(|name, m| {
            if let Some(parent) = edge.get(name) {
                *m = m.compose(*parent);
                true
            } else {
                false
            }
        });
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

    #[test]
    fn pbd_chain_inherits_nearest_ancestor_matrix_for_missing_bones() {
        let sk = ModelSkeleton {
            bone_names: vec![
                "n_root".into(),
                "j_kao".into(),
                "j_kami_a".into(),
                "j_kami_b".into(),
                "j_kosi".into(),
                "n_sippo_a".into(),
            ],
            parent_indices: vec![-1, 0, 1, 2, 0, 4],
            rest_pose: vec![crate::assets::BoneTransform::IDENTITY; 6],
            body_scaling: None,
        };
        let scale = |sx: f32, sy: f32, sz: f32, ty: f32| {
            Matrix([[sx, 0., 0., 0.], [0., sy, 0., ty], [0., 0., sz, 0.]])
        };
        let child_kao = scale(0.92, 0.96, 0.92, -0.01);
        let child_kami_a = scale(0.95, 0.90, 0.92, 0.08);
        let child_kosi = scale(0.91, 0.91, 0.92, 0.05);
        let parent_kao = scale(1.00, 1.01, 1.01, -0.13);
        let parent_sippo_a = scale(1.0, 1.0, 1.0, -0.04);

        // Edge 0 (wearer -> mid) has j_kami_a and j_kosi, omits j_kami_b & n_sippo_a.
        // Edge 1 (mid -> root) has j_kao and n_sippo_a, omits j_kami_a & j_kami_b.
        let chain = PbdDeformChain {
            edges: vec![
                HashMap::from([
                    (b"j_kao".as_slice(), child_kao),
                    (b"j_kami_a".as_slice(), child_kami_a),
                    (b"j_kosi".as_slice(), child_kosi),
                ]),
                HashMap::from([
                    (b"j_kao".as_slice(), parent_kao),
                    (b"n_sippo_a".as_slice(), parent_sippo_a),
                ]),
            ],
            used_epbd: false,
        };

        // Direct match on both edges:
        assert_eq!(
            chain.matrix_for_bone("j_kao", Some(&sk)),
            Some(child_kao.compose(parent_kao))
        );
        // j_kami_a hits child edge directly, inherits j_kao on parent edge:
        assert_eq!(
            chain.matrix_for_bone("j_kami_a", Some(&sk)),
            Some(child_kami_a.compose(parent_kao))
        );
        // j_kami_b inherits j_kami_a on child edge and j_kao on parent edge:
        assert_eq!(
            chain.matrix_for_bone("j_kami_b", Some(&sk)),
            Some(child_kami_a.compose(parent_kao))
        );
        // n_sippo_a inherits j_kosi on child edge and hits n_sippo_a on parent edge:
        assert_eq!(
            chain.matrix_for_bone("n_sippo_a", Some(&sk)),
            Some(child_kosi.compose(parent_sippo_a))
        );
        // Unknown bone not in skeleton returns None (falls back to bind-pose / identity).
        assert_eq!(chain.matrix_for_bone("j_ex_unknown", Some(&sk)), None);
    }

    #[test]
    #[ignore = "requires XIV_GAME_DIR with human.pbd and character SKLBs"]
    fn retail_epbd_selectors_and_missing_bone_inheritance() -> anyhow::Result<()> {
        let game_dir = std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| {
            format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap())
        });
        let mut game = SqPackResource::from_existing(&game_dir);
        let bytes = game.read(HUMAN_PBD)?;
        let table = Pbd::parse(&bytes)?;
        let sk_101 = crate::assets::load_skeleton_from_sklb_bytes(
            &game.read(&crate::assets::character_skeleton_path(101))?,
        )?;

        // 1. All 4 retail EPBD entries resolve for direct-parent AND ancestor c0101 models.
        for (wearer, model, selectors) in [
            (1501u16, 901u16, &[1u16][..]),
            (1501, 101, &[1]),
            (1601, 201, &[1]),
            (1601, 101, &[1]),
            (1701, 101, &[1]),
            (1801, 201, &[1, 2, 3, 4, 6]),
            (1801, 101, &[1, 2, 3, 4, 6]),
        ] {
            let main_chain = resolve_chain(table, wearer, model, None)?;
            assert!(!main_chain.used_epbd());
            let main_kao = main_chain.matrix_for_bone("j_kao", Some(&sk_101)).unwrap();
            let main_kubi = main_chain.matrix_for_bone("j_kubi", Some(&sk_101)).unwrap();
            for &sel in selectors {
                let epbd_chain = resolve_chain(table, wearer, model, Some(sel))?;
                assert!(epbd_chain.used_epbd(), "c{wearer:04}<-c{model:04} sel={sel}");
                let epbd_kao = epbd_chain.matrix_for_bone("j_kao", Some(&sk_101)).unwrap();
                let epbd_kubi = epbd_chain.matrix_for_bone("j_kubi", Some(&sk_101)).unwrap();
                let max_diff = |a: Matrix, b: Matrix| {
                    (0..3)
                        .flat_map(|r| (0..4).map(move |c| (a.0[r][c] - b.0[r][c]).abs()))
                        .fold(0.0f32, f32::max)
                };
                // Head bone differs materially between main PBD and EPBD; neck/body bones match within float tolerance.
                assert!(
                    max_diff(epbd_kao, main_kao) > 0.01,
                    "j_kao should use EPBD on c{wearer:04} sel={sel}"
                );
                assert!(
                    max_diff(epbd_kubi, main_kubi) < 1e-5,
                    "j_kubi should stay identical on c{wearer:04}: diff={}",
                    max_diff(epbd_kubi, main_kubi)
                );
            }
            // Selector 0 or unknown selector falls back to main PBD cleanly.
            let fallback = resolve_chain(table, wearer, model, Some(99))?;
            assert!(!fallback.used_epbd());
            assert_eq!(fallback.matrix_for_bone("j_kao", Some(&sk_101)), Some(main_kao));
        }

        // 2. Missing-bone ancestor inheritance recovers PBD matrices previously dropped.
        let c1401_to_101 = resolve_chain(table, 1401, 101, None)?;
        let exact_1401 = matrices(table, 1401, 101)?;
        assert!(!exact_1401.contains_key(b"j_kami_a".as_slice()));
        assert!(!exact_1401.contains_key(b"n_sippo_a".as_slice()));
        assert!(!exact_1401.contains_key(b"n_hara_noanim_trans".as_slice()));
        assert!(c1401_to_101.matrix_for_bone("j_kami_a", Some(&sk_101)).is_some());
        assert!(c1401_to_101.matrix_for_bone("j_kami_b", Some(&sk_101)).is_some());
        assert!(c1401_to_101.matrix_for_bone("n_sippo_a", Some(&sk_101)).is_some());
        assert!(c1401_to_101.matrix_for_bone("n_hara_noanim_trans", Some(&sk_101)).is_some());

        let c1701_to_101 = resolve_chain(table, 1701, 101, None)?;
        assert_eq!(
            c1701_to_101.matrix_for_bone("n_sippo_b", Some(&sk_101)),
            c1701_to_101.matrix_for_bone("n_sippo_a", Some(&sk_101))
        );
        Ok(())
    }
}
