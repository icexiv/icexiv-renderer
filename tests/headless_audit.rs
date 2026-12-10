#![cfg(all(feature = "assembly-audit", not(target_arch = "wasm32")))]

use anyhow::{Result, ensure};
use icexiv_renderer::assets::{Resource, SqPackResource};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

#[test]
#[ignore = "requires the retail CDN and recipe snapshot in XIV_AUDIT_DB"]
fn retail_audit_cli_serial_and_sharded_agree_on_five_routes() -> Result<()> {
    let db = std::env::var("XIV_AUDIT_DB")?;
    let dir = tempfile::tempdir()?;
    let mut runs = Vec::new();
    for jobs in ["1", "2"] {
        let path = dir.path().join(format!("{jobs}.jsonl"));
        let output = Command::new(env!("CARGO_BIN_EXE_icexiv-item-audit"))
            .args([
                "--db",
                &db,
                "--items",
                "100,6003,6475,12040,30690",
                "--jobs",
                jobs,
                "--out",
            ])
            .arg(&path)
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let rows = fs::read_to_string(path)?
            .lines()
            .map(serde_json::from_str::<Value>)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(rows.len(), 6);
        let source = &rows[0]["source"];
        assert_eq!(source["items"], 5);
        assert_eq!(source["runItems"], 5);
        assert_eq!(source["boundary"], "CPU assembly");
        for (row, (id, route, status)) in rows[1..].iter().zip([
            (100, "weapon", "prepared"),
            (6003, "companion", "prepared-with-notes"),
            (6475, "outdoor", "prepared"),
            (12040, "emote", "prepared-with-notes"),
            (30690, "equipment", "prepared"),
        ]) {
            assert_eq!(row["id"], id);
            assert_eq!(row["route"], route);
            assert_eq!(row["status"], status);
            assert!(!row["entities"].as_array().unwrap().is_empty());
        }
        runs.push(rows);
    }
    assert_eq!(runs[0], runs[1]);
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let assets = Path::new(&db).join("cdn/assets");
    for (row, path) in runs[0][1..].iter().zip([
        "chara/weapon/w0201/obj/body/b0001/model/w0201b0001.mdl",
        "chara/monster/m8003/obj/body/b0001/model/m8003b0001.mdl",
        "bgcommon/hou/outdoor/general/0004/bgparts/gar_b0_m0004.mdl",
        "chara/human/c1101/animation/a0001/bt_common/emote/dance01_loop.pap",
        "chara/equipment/e0672/model/c0101e0672_top.mdl",
    ]) {
        let event = json!(["read", path, "loaded"]);
        assert!(
            row["entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["resources"].as_array().unwrap().contains(&event))
        );
        // The CLI checks the Merkle tree and blob digest on every cache miss.
        // Independently match the traced descriptor to its original SqPack bytes.
        let mut hash = runs[0][0]["source"]["vfsRoot"].as_str().unwrap().to_owned();
        loop {
            let index = assets
                .join("index")
                .join(&hash[..2])
                .join(format!("{hash}.json"));
            let node: Value = serde_json::from_slice(&fs::read(index)?)?;
            if node["kind"] == "leaf" {
                let digest = node["entries"][path].as_str().unwrap();
                ensure!(
                    game.read(path)?
                        == fs::read(assets.join("blobs").join(&digest[..2]).join(digest))?,
                    "CDN differs from SqPack at {path}"
                );
                break;
            }
            let i = node["keys"]
                .as_array()
                .unwrap()
                .partition_point(|key| key.as_str().unwrap() <= path);
            hash = node["children"][i].as_str().unwrap().to_owned();
        }
    }
    let invalid = Command::new(env!("CARGO_BIN_EXE_icexiv-item-audit"))
        .args(["--db", &db, "--jobs", "0"])
        .output()?;
    assert_eq!(invalid.status.code(), Some(1));
    Ok(())
}
