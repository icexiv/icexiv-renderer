use super::{Options, recipe::Recipes, sha256};
use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};

#[derive(Deserialize)]
struct Routes {
    source: Value,
    rows: Vec<Value>,
}

pub struct Inputs {
    pub assets: PathBuf,
    pub source: Value,
    pub selected: Vec<Value>,
    pub recipes: Recipes,
}

pub fn id(item: &Value) -> Result<u32> {
    Ok(item["id"].as_u64().context("invalid item ID")?.try_into()?)
}

impl Inputs {
    pub fn load(options: &Options) -> Result<Self> {
        let db = &options.db;
        let assets = db.join("cdn/assets");
        let vfs: Value = serde_json::from_slice(&fs::read(assets.join("manifest.json"))?)?;
        let data = db.join("cdn/data");
        let manifest: Value = serde_json::from_slice(&fs::read(data.join("manifest.json"))?)?;
        let database = &manifest["files"]["database"];
        let path = data.join(database["path"].as_str().context("missing database path")?);
        let db_hash = sha256(&fs::read(&path)?);
        ensure!(
            database["sha256"] == db_hash,
            "SQLite differs from manifest"
        );
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt = conn.prepare("SELECT id, name, preview_json FROM items")?;
        let mut cursor = stmt.query([])?;
        let mut items = HashMap::new();
        while let Some(row) = cursor.next()? {
            let id: u32 = row.get(0)?;
            let name: String = row.get(1)?;
            let preview = row
                .get::<_, Option<String>>(2)?
                .map(|s| serde_json::from_str::<Value>(&s))
                .transpose()?;
            items.insert(id, json!({ "id": id, "name": name, "preview": preview }));
        }
        let bytes = fs::read(db.join("static/docs/item-routes.json.gz"))?;
        let routes: Routes = serde_json::from_reader(GzDecoder::new(&bytes[..]))?;
        let mut seen = HashSet::new();
        let mut selected = Vec::new();
        let requested: HashSet<_> = options.items.iter().copied().collect();
        for route in routes.rows {
            let id = id(&route)?;
            let item = items
                .get(&id)
                .with_context(|| format!("SQLite missing item {id}"))?;
            ensure!(
                seen.insert(id)
                    && item["name"] == route["name"]
                    && item["preview"] == route["preview"],
                "SQLite differs from route {id}"
            );
            if (!requested.is_empty() && !requested.contains(&id))
                || id < options.min_id
                || id > options.max_id
            {
                continue;
            }
            let mut record = item.clone();
            if item["preview"]["kind"] == "outfit" {
                record["members"] = json!(
                    item["preview"]["itemIds"]
                        .as_array()
                        .context("invalid outfit members")?
                        .iter()
                        .map(|v| v
                            .as_u64()
                            .and_then(|n| u32::try_from(n).ok())
                            .and_then(|n| items.get(&n)))
                        .collect::<Vec<_>>()
                );
            }
            selected.push(record);
        }
        ensure!(
            seen.len() == items.len(),
            "SQLite items differ from route count"
        );
        ensure!(requested.is_subset(&seen), "requested ID absent from DB");
        let recipes = Recipes::load(db)?;
        let source = json!({
            "vfsRoot": vfs["vfsRoot"].as_str().context("missing VFS root")?, "gameVersion": vfs["gameVersion"],
            "csvCommit": routes.source["csvCommit"], "resolverSha256": routes.source["resolverSha256"],
            "databaseSha256": db_hash, "routesSha256": sha256(&bytes), "nativeSha256": sha256(&fs::read(std::env::current_exe()?)?),
            "recipeSha256": recipes.digests(), "runItems": selected.len(),
            "selection": "first target, default mode, first part/form, no dye", "boundary": "CPU assembly"
        });
        Ok(Self {
            assets,
            selected,
            source,
            recipes,
        })
    }
}
