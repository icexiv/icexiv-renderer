//! Public API contract and inventory guard for `icexiv-renderer` `0.1.0-alpha.1+`.
//!
//! 1. Verifies that the recommended host boundary (`prelude`, `assets`,
//!    `scene`, `render`, `diagnostics`) works end-to-end without `legacy`.
//! 2. Rejects accidental `pub use ...::*;` glob exports on root/domain modules.
//! 3. Compares the top-level public export inventory against `api-inventory.txt`
//!    so unexpected public additions fail CI. Run with `UPDATE_API_INVENTORY=1`
//!    when intentionally updating the public API surface.

use std::path::Path;

use icexiv_renderer::prelude::*;

#[test]
fn new_host_can_load_compile_and_advance_scene_using_only_prelude() {
    let mut assets = Assets::new();
    let model_id = assets.insert_model(ModelAsset::default());
    assert_eq!(assets.model_count(), 1);
    assert!(assets.contains_model(model_id));

    let doc = SceneDocument {
        entities: vec![SceneEntityDoc {
            id: "hero".into(),
            transform: None,
            motion: None,
            asset: Some(EntityAssetSpec::Mesh {
                model: "chara/test.mdl".into(),
                materials: None,
                variant: None,
                sklb: None,
                animation: None,
            }),
            variants: None,
        }],
        ..Default::default()
    };
    let compiled = compile_scene_document(&doc, None).unwrap();
    assert_eq!(compiled.instances.len(), 1);

    let mut scene = Scene::new();
    let entity = scene
        .add_entity(EntitySpec {
            name: Some("hero".into()),
            model: model_id,
            ..Default::default()
        })
        .unwrap();
    scene.advance(&assets, 1.0 / 60.0).unwrap();
    assert!(scene.entity(entity).unwrap().visible);

    let caps = Renderer::capabilities();
    assert_eq!(caps.version, 1);
    assert!(caps.settings.iter().any(|s| s.id == "msaa"));

    let event = DiagnosticEvent::info(
        DiagnosticDomain::Scene,
        DiagnosticCode::Other,
        "scene ready",
    )
    .with_entity("hero");
    scene.push_diagnostic(event);
    assert_eq!(scene.diagnostics().len(), 1);
}

#[test]
fn async_resource_and_sync_wrapper_work_from_prelude() {
    let mem = MemoryResource::new(std::collections::HashMap::from([(
        "chara/sample.bin".to_owned(),
        vec![1, 2, 3],
    )]));
    let async_res = mem.into_async();
    let batch = futures_executor::block_on(async_res.read_batch(&[
        AssetRequest::required("chara/sample.bin"),
        AssetRequest::optional("chara/absent.bin"),
    ]));
    assert_eq!(batch[0].as_ref().unwrap().as_bytes(), Some(&[1, 2, 3][..]));
    assert_eq!(batch[1].as_ref().unwrap(), &AssetResponse::NotFound);
}

#[cfg(feature = "legacy")]
#[test]
#[allow(deprecated)]
fn legacy_module_remains_compilable_during_migration_window() {
    use icexiv_renderer::legacy::{
        CharaModelData, CharacterAssemblyData, EffectAssets, EffectPlayer, EquipmentModelData,
        FurnitureModelData, ModelRenderer, WeaponModelData, WeaponRenderOptions, WeaponRenderer,
    };
    let _: Option<EffectPlayer> = None;
    let _: Option<EffectAssets> = None;
    let _: Option<WeaponModelData> = None::<LoadedModel>;
    let _: Option<EquipmentModelData> = None::<LoadedModel>;
    let _: Option<FurnitureModelData> = None::<LoadedModel>;
    let _: Option<CharaModelData> = None::<LoadedModel>;
    let _: Option<CharacterAssemblyData> = None::<LoadedModel>;
    let _: Option<WeaponRenderer> = None::<ModelRenderer>;
    let _: Option<WeaponRenderOptions> = None::<ModelRenderOptions>;
}

const GUARDED_SURFACE_FILES: &[&str] = &[
    "src/lib.rs",
    "src/prelude.rs",
    "src/diagnostics.rs",
    "src/assets/mod.rs",
    "src/render/mod.rs",
    "src/scene/mod.rs",
    "src/legacy.rs",
];

fn extract_public_declarations(source: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut lines = source.lines().peekable();
    while let Some(raw) = lines.next() {
        let trimmed = raw.trim();
        if trimmed.starts_with("//") || trimmed.starts_with("pub(crate)") || trimmed.starts_with("pub(super)") {
            continue;
        }
        let is_pub_decl = trimmed.starts_with("pub mod ")
            || trimmed.starts_with("pub use ")
            || trimmed.starts_with("pub struct ")
            || trimmed.starts_with("pub enum ")
            || trimmed.starts_with("pub trait ")
            || trimmed.starts_with("pub type ")
            || trimmed.starts_with("pub fn ")
            || trimmed.starts_with("pub const ");
        if !is_pub_decl {
            continue;
        }
        let mut decl = trimmed.to_owned();
        if decl.starts_with("pub use ") || decl.starts_with("pub type ") {
            while !decl.ends_with(';') {
                if let Some(next) = lines.next() {
                    decl.push(' ');
                    decl.push_str(next.trim());
                } else {
                    break;
                }
            }
        } else if let Some(idx) = decl.find('{') {
            decl.truncate(idx);
            decl = decl.trim_end().to_owned();
        }
        items.push(decl);
    }
    items
}

#[test]
fn root_and_domain_modules_have_no_public_glob_exports() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in GUARDED_SURFACE_FILES {
        let content = std::fs::read_to_string(manifest_dir.join(rel)).unwrap();
        for decl in extract_public_declarations(&content) {
            assert!(
                !(decl.starts_with("pub use ") && decl.contains("::*")),
                "unexpected public glob export in {rel}: {decl}"
            );
        }
    }
}

#[test]
fn public_api_inventory_matches_snapshot() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut generated = String::from(
        "# Public API inventory snapshot for icexiv-renderer (0.1.0-alpha.1+).\n\
         # Run `UPDATE_API_INVENTORY=1 cargo test --test public_api` after intentional API changes.\n",
    );
    for rel in GUARDED_SURFACE_FILES {
        generated.push_str(&format!("\n[{rel}]\n"));
        let content = std::fs::read_to_string(manifest_dir.join(rel)).unwrap();
        for decl in extract_public_declarations(&content) {
            generated.push_str(&decl);
            generated.push('\n');
        }
    }

    let snapshot_path = manifest_dir.join("api-inventory.txt");
    if std::env::var_os("UPDATE_API_INVENTORY").is_some() {
        std::fs::write(&snapshot_path, &generated).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&snapshot_path)
        .expect("api-inventory.txt must exist; run UPDATE_API_INVENTORY=1 cargo test --test public_api");
    assert_eq!(
        expected, generated,
        "Public API surface changed! Review diff or update with UPDATE_API_INVENTORY=1 cargo test --test public_api"
    );
}
