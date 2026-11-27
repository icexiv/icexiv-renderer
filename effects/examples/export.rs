//! Record the actual files read by the same loaders used by the WebAssembly viewer.
//! Args: game directory, CAS directory, optional --owner (only model+rig).
//! Input: one packed weapon id, or one JSON owner descriptor per line.
use anyhow::{Result, ensure};
use physis::resource::{Resource, SqPackResource};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead},
    path::PathBuf,
};

#[derive(Clone)]
struct Recording {
    game: SqPackResource,
    files: BTreeMap<String, Vec<u8>>,
}
impl Resource for Recording {
    fn read(&mut self, path: &str) -> physis::Result<Vec<u8>> {
        let bytes = self.game.read(path)?;
        self.files
            .entry(path.to_owned())
            .or_insert_with(|| bytes.clone());
        Ok(bytes)
    }
    fn exists(&mut self, path: &str) -> bool {
        self.game.exists(path)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum OwnerSpec {
    /// Legacy numeric line: packed weapon model id.
    Weapon { main: u64 },
    /// Armor, accessory or facewear. `slot` is the EquipSlotCategory.
    Equipment {
        main: u64,
        slot: u32,
        #[serde(default = "default_race")]
        race: u16,
        #[serde(default)]
        model_path: Option<String>,
    },
    /// Mount, minion, ornament or demihuman barding.
    Chara {
        model: u16,
        base: u16,
        #[serde(default = "default_variant")]
        variant: u16,
        #[serde(default)]
        demihuman: bool,
        #[serde(default = "default_chara_kind")]
        chara_kind: String,
        #[serde(default)]
        model_path: Option<String>,
    },
}

fn default_race() -> u16 {
    101
}
fn default_variant() -> u16 {
    1
}
fn default_chara_kind() -> String {
    "minion".to_owned()
}

fn owner_path(model: &assets::WeaponModelData) -> Result<&str> {
    model
        .loaded_paths
        .iter()
        .find(|path| path.ends_with(".mdl"))
        .map(String::as_str)
        .ok_or_else(|| anyhow::anyhow!("missing loaded MDL path"))
}

fn record(r: &mut Recording, root: &std::path::Path, value: Value) -> Result<Value> {
    let total: usize = r.files.values().map(Vec::len).sum();
    ensure!(
        total <= 128 << 20
            && r.files.len() <= 1024
            && r.files.values().all(|v| v.len() <= 64 << 20),
        "effect bundle exceeds viewer budget"
    );
    let mut files = BTreeMap::new();
    for (name, bytes) in &r.files {
        let sha = format!("{:x}", Sha256::digest(bytes));
        let path = root.join(&sha[..2]).join(&sha[2..]);
        if !path.exists() {
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(&path, bytes)?;
        }
        files.insert(name.clone(), sha);
    }
    let mut value = value;
    value["files"] = json!(files);
    Ok(value)
}

fn sample_weapon(
    r: &mut Recording,
    raw: u64,
    root: &std::path::Path,
    owner_only: bool,
) -> Result<Option<Value>> {
    use assets::{ImcFile, PackedModelId, weapon_vfx_imc_path};
    let key = PackedModelId::from_raw(raw);
    let imc_path = weapon_vfx_imc_path(key.model_id, key.body_id);
    if !owner_only {
        let bytes = match r.game.read(&imc_path) {
            Ok(b) => b,
            Err(physis::Error::FileNotFound { .. }) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let imc = ImcFile::parse(&bytes)?;
        if imc
            .subset_for_variant(key.variant_id)
            .first()
            .is_none_or(|e| e.vfx == 0)
        {
            return Ok(None);
        }
    }
    r.files.clear();
    let a = if owner_only {
        icexiv_effects::EffectAssets::load_owner(r, raw)?
    } else {
        icexiv_effects::EffectAssets::load(r, raw)?
    };
    let mounts = a.mounts();
    let owner = a
        .owner_path()
        .ok_or_else(|| anyhow::anyhow!("missing loaded MDL path"))?;
    let diagnostics = a.diagnostics();
    let mut value = json!({
        "kind": "weapon",
        "main": raw.to_string(),
        "owner": owner,
        "mounts": mounts.attachments.iter().map(|m| &m.data.avfx_path).collect::<Vec<_>>(),
        "diagnostics": diagnostics,
    });
    if !owner_only {
        value["textures"] = json!(
            mounts
                .attachments
                .iter()
                .map(|m| &m.data.file.texture_paths)
                .collect::<Vec<_>>()
        );
    }
    Ok(Some(record(r, root, value)?))
}

fn sample_equipment(
    r: &mut Recording,
    main: u64,
    slot: u32,
    race: u16,
    model_path: Option<&str>,
    root: &std::path::Path,
) -> Result<Option<Value>> {
    use assets::{EquipmentModelLoadRequest, PackedEquipmentModelId};
    if let Some(path) = model_path {
        if icexiv_effects::item_vfx::equipment_vfx_id(
            r,
            path,
            PackedEquipmentModelId::from_raw(main).variant_id,
        )?
        .is_none()
        {
            return Ok(None);
        }
    }
    let req = EquipmentModelLoadRequest {
        item_id: 0,
        item_name: String::new(),
        model_main: main,
        model_sub: 0,
        equip_slot_category: slot,
        race_id: race,
        stain_ids: [0, 0],
    };
    r.files.clear();
    let data = assets::load_equipment_model_from_resource(r, &req)?;
    let variant = PackedEquipmentModelId::from_raw(main).variant_id;
    let paths: Vec<String> = data
        .loaded_paths
        .iter()
        .filter(|path| model_path.is_none_or(|wanted| path.as_str() == wanted))
        .cloned()
        .collect();
    let mounts = icexiv_effects::item_vfx::load_equipment_attachments_from_resource(
        r, &paths, variant, None,
    )?;
    let Some(mounts) = mounts else {
        return Ok(None);
    };
    let owner = model_path.unwrap_or(owner_path(&data)?);
    let prefix = if slot == 9 || slot == 10 || slot == 11 || slot == 12 {
        "a"
    } else {
        "e"
    };
    let model = PackedEquipmentModelId::from_raw(main);
    let value = json!({
        "kind": "standalone",
        "main": main.to_string(),
        "owner": owner,
        "standalone": {
            "kind": "equipment",
            "modelMain": main.to_string(),
            "modelSub": "0",
            "equipSlotCategory": slot,
            "raceId": race,
            "stainIds": [0, 0],
            "itemId": 0,
        },
        "mounts": mounts.attachments.iter().map(|m| &m.data.avfx_path).collect::<Vec<_>>(),
        "diagnostics": mounts.diagnostic_groups().into_iter().map(|g| g.message).collect::<Vec<_>>(),
        "textures": mounts.attachments.iter().map(|m| &m.data.file.texture_paths).collect::<Vec<_>>(),
        "set": format!("{prefix}{:04}", model.set_id),
        "variant": variant,
    });
    Ok(Some(record(r, root, value)?))
}

fn sample_chara(
    r: &mut Recording,
    model: u16,
    base: u16,
    variant: u16,
    demihuman: bool,
    chara_kind: &str,
    model_path: Option<&str>,
    root: &std::path::Path,
) -> Result<Option<Value>> {
    use assets::{CharaModelKind, CharaModelLoadRequest, CharaModelType, PackedCharaModelId};
    let req = CharaModelLoadRequest {
        item_id: 0,
        item_name: String::new(),
        kind: if chara_kind == "mount" {
            CharaModelKind::Mount
        } else {
            CharaModelKind::Minion
        },
        model: PackedCharaModelId {
            model_id: model,
            base_id: base,
            variant_id: variant.max(1),
            chara_type: if demihuman {
                CharaModelType::Demihuman
            } else {
                CharaModelType::Monster
            },
        },
    };
    if let Some(path) = model_path {
        if icexiv_effects::item_vfx::chara_vfx_id(r, path, variant.max(1))?.is_none() {
            return Ok(None);
        }
    }
    r.files.clear();
    let (data, _skeleton) = assets::load_chara_model_with_skeleton_from_resource(r, &req)?;
    let paths: Vec<String> = data
        .loaded_paths
        .iter()
        .filter(|path| model_path.is_none_or(|wanted| path.as_str() == wanted))
        .cloned()
        .collect();
    let mounts = icexiv_effects::item_vfx::load_chara_attachments_from_resource(
        r,
        &paths,
        variant.max(1),
        None,
    )?;
    let Some(mounts) = mounts else {
        return Ok(None);
    };
    let owner = model_path.unwrap_or(owner_path(&data)?);
    let value = json!({
        "kind": "standalone",
        "main": format!("{model}:{base}:{variant}"),
        "owner": owner,
        "standalone": {
            "kind": "chara",
            "charaKind": chara_kind,
            "modelId": model,
            "baseId": base,
            "variantId": variant.max(1),
            "isDemihuman": demihuman,
        },
        "mounts": mounts.attachments.iter().map(|m| &m.data.avfx_path).collect::<Vec<_>>(),
        "diagnostics": mounts.diagnostic_groups().into_iter().map(|g| g.message).collect::<Vec<_>>(),
        "textures": mounts.attachments.iter().map(|m| &m.data.file.texture_paths).collect::<Vec<_>>(),
    });
    Ok(Some(record(r, root, value)?))
}

fn sample(
    r: &mut Recording,
    line: &str,
    root: &std::path::Path,
    owner_only: bool,
) -> Result<Option<Value>> {
    let line = line.trim();
    if let Ok(raw) = line.parse::<u64>() {
        return sample_weapon(r, raw, root, owner_only);
    }
    let spec: OwnerSpec = serde_json::from_str(line)?;
    if owner_only {
        // Owner-only export currently exists for weapons (offhand geometry).
        anyhow::bail!("--owner accepts packed weapon ids only");
    }
    match spec {
        OwnerSpec::Weapon { main } => sample_weapon(r, main, root, false),
        OwnerSpec::Equipment {
            main,
            slot,
            race,
            model_path,
        } => sample_equipment(r, main, slot, race, model_path.as_deref(), root),
        OwnerSpec::Chara {
            model,
            base,
            variant,
            demihuman,
            chara_kind,
            model_path,
        } => sample_chara(
            r,
            model,
            base,
            variant,
            demihuman,
            &chara_kind,
            model_path.as_deref(),
            root,
        ),
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let game = args.next().expect("game directory");
    let root = PathBuf::from(args.next().expect("CAS directory"));
    let owner_only = match args.next().as_deref() {
        None => false,
        Some("--owner") => true,
        Some(v) => anyhow::bail!("unknown option: {v}"),
    };
    let mut r = Recording {
        game: SqPackResource::from_existing(&game),
        files: BTreeMap::new(),
    };
    for line in io::stdin().lock().lines() {
        let line = line?;
        println!(
            "{}",
            match sample(&mut r, &line, &root, owner_only) {
                Ok(Some(v)) => v,
                Ok(None) => json!(null),
                Err(e) => json!({"error":format!("{e:#}")}),
            }
        );
    }
    Ok(())
}
