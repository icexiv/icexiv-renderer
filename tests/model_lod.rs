#![cfg(not(target_arch = "wasm32"))]

use anyhow::{Result, ensure};
use icexiv_renderer::assets::{Resource, SqPackResource, loaders::meshes_from_mdl_bytes};
use std::collections::BTreeSet;

#[test]
#[ignore = "reads four authored terrain plates from XIV_GAME_DIR"]
fn retail_plate_meshes_and_declarations_follow_each_lod() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    for (path, expected) in [
        (
            "bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl",
            vec![(0, 8, 96), (1, 17, 36), (2, 26, 27)],
        ),
        (
            "bg/ffxiv/wil_w1/dun/w1d4/bgplate/0050.mdl",
            vec![(0, 9, 30), (1, 19, 30), (2, 27, 30)],
        ),
        ("bg/ex1/01_roc_r2/dun/r2d1/bgplate/0111.mdl", vec![]),
    ] {
        let bytes = game.read(path)?;
        let meshes = meshes_from_mdl_bytes(path, &bytes)?;
        let levels: BTreeSet<_> = meshes.iter().map(|m| m.lod.level).collect();
        ensure!(
            levels == BTreeSet::from([0, 1, 2]),
            "{path} levels {levels:?}"
        );
        let fog: Vec<_> = meshes
            .iter()
            .filter(|m| m.mesh_category.as_deref() == Some("verticalFog"))
            .map(|m| (m.lod.level, m.part_index, m.indices.len()))
            .collect();
        ensure!(
            fog == expected,
            "{path} fog meshes {fog:?}, expected {expected:?}"
        );
        println!("{path} fog (LOD, global mesh, index count) {fog:?}");
    }

    let path = "bg/ex1/01_roc_r2/fld/r2f1/bgplate/0186.mdl";
    let bytes = game.read(path)?;
    let mdl = icexiv_data::mdl::Mdl::parse(&bytes)?;
    let meshes = meshes_from_mdl_bytes(path, &bytes)?;
    let mut edge_meshes = [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()];
    for mesh in meshes {
        let level = usize::from(mesh.lod.level);
        let geometry = mdl.geometry(level, mesh.part_index as usize)?;
        if geometry
            .declaration()?
            .any(|e| e.usage == 4 && e.usage_index == 5)
        {
            edge_meshes[level].insert(mesh.part_index);
        }
    }
    println!("{path} TEXCOORD5 meshes by LOD {edge_meshes:?}");
    ensure!(edge_meshes == [BTreeSet::new(), (9..=14).collect(), (16..=21).collect()]);
    Ok(())
}
