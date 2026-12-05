use crate::assets::chara_models::{CharaCatalogItem, CharaModelKind, PackedCharaModelId};
use crate::assets::model::{ModelLoadCandidateStatus, ModelLoadRole};
use crate::assets::resource::AsyncResource;
use std::collections::HashMap;
use super::chara::{CharaModelLoadRequest, load_chara_model_from_async_resource};

use crate::assets::chara_models::CharaModelType;
use crate::assets::mdl_geometry::tests::fixture_mdl_with_normal_and_glass_mesh;
use crate::assets::model::weapon_model_mesh_component_index;

#[derive(Default)]
struct MockAsyncResource {
    files: HashMap<String, Vec<u8>>,
}

impl MockAsyncResource {
    fn with_bytes(mut self, path: &str, bytes: Vec<u8>) -> Self {
        self.files.insert(path.to_string(), bytes);
        self
    }
}

impl AsyncResource for MockAsyncResource {
    async fn read(&self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
        self.files.get(path).cloned().ok_or_else(|| crate::assets::resource::ResourceError::FileNotFound { path: path.to_owned() })
    }
}

fn monster_request() -> CharaModelLoadRequest {
    CharaModelLoadRequest {
        item_id: 100,
        item_name: "爆弹仔".to_string(),
        kind: CharaModelKind::Minion,
        model: PackedCharaModelId {
            model_id: 8003,
            base_id: 1,
            variant_id: 1,
            chara_type: CharaModelType::Monster,
        },
    }
}

fn demihuman_request() -> CharaModelLoadRequest {
    CharaModelLoadRequest {
        item_id: 200,
        item_name: "专属陆行鸟".to_string(),
        kind: CharaModelKind::Mount,
        model: PackedCharaModelId {
            model_id: 1,
            base_id: 1,
            variant_id: 1,
            chara_type: CharaModelType::Demihuman,
        },
    }
}

#[test]
fn chara_request_builds_from_catalog_item() {
    let item = CharaCatalogItem {
        id: 100,
        kind: CharaModelKind::Minion,
        name: "爆弹仔".to_string(),
        icon: 2598,
        model: PackedCharaModelId {
            model_id: 8003,
            base_id: 1,
            variant_id: 1,
            chara_type: CharaModelType::Monster,
        },
    };
    assert_eq!(CharaModelLoadRequest::from(&item), monster_request());
}

#[test]
fn monster_load_merges_nothing_but_succeeds_with_single_mdl() {
    let mdl = "chara/monster/m8003/obj/body/b0001/model/m8003b0001.mdl";
    let mut resource =
        MockAsyncResource::default().with_bytes(mdl, fixture_mdl_with_normal_and_glass_mesh());

    let data = futures_executor::block_on(load_chara_model_from_async_resource(
        &mut resource,
        &monster_request(),
    ))
    .expect("monster mdl should load");

    assert_eq!(data.meshes.len(), 2);
    assert_eq!(data.loaded_paths, [mdl.to_string()]);
    assert_eq!(data.model_main.model_id, 8003);
    assert_eq!(data.model_main.body_id, 1);
    assert_eq!(data.model_main.variant_id, 1);
    assert!(data.model_sub.is_none());
    assert!(data.load_diagnostics.is_empty());
}

#[test]
fn monster_load_reports_missing_mdl() {
    let mut resource = MockAsyncResource::default();
    let error = futures_executor::block_on(load_chara_model_from_async_resource(
        &mut resource,
        &monster_request(),
    ))
    .expect_err("missing monster mdl must fail");
    assert!(format!("{error:#}").contains("m8003b0001.mdl"));
}

#[test]
fn demihuman_load_merges_existing_slots_and_skips_missing() {
    let met = "chara/demihuman/d0001/obj/equipment/e0001/model/d0001e0001_met.mdl";
    let top = "chara/demihuman/d0001/obj/equipment/e0001/model/d0001e0001_top.mdl";
    let mut resource = MockAsyncResource::default()
        .with_bytes(met, fixture_mdl_with_normal_and_glass_mesh())
        .with_bytes(top, fixture_mdl_with_normal_and_glass_mesh());

    let data = futures_executor::block_on(load_chara_model_from_async_resource(
        &mut resource,
        &demihuman_request(),
    ))
    .expect("existing demihuman slots should load");

    // 两个槽位各 2 个网格，合并为一个模型，component 按 MDL 序号区分。
    assert_eq!(data.meshes.len(), 4);
    assert_eq!(
        data.loaded_paths,
        [met.to_string(), top.to_string()],
        "glv/dwn/sho 缺失应静默跳过"
    );
    assert!(data.load_diagnostics.is_empty());
    let components = data
        .meshes
        .iter()
        .map(|mesh| weapon_model_mesh_component_index(&data, mesh))
        .collect::<Vec<_>>();
    assert_eq!(components, [0, 0, 1, 1]);
}

#[test]
fn demihuman_load_records_parse_errors_but_not_absent_slots() {
    let met = "chara/demihuman/d0001/obj/equipment/e0001/model/d0001e0001_met.mdl";
    let top = "chara/demihuman/d0001/obj/equipment/e0001/model/d0001e0001_top.mdl";
    let mut resource = MockAsyncResource::default()
        .with_bytes(met, b"not an mdl".to_vec())
        .with_bytes(top, fixture_mdl_with_normal_and_glass_mesh());

    let data = futures_executor::block_on(load_chara_model_from_async_resource(
        &mut resource,
        &demihuman_request(),
    ))
    .expect("one valid slot is enough to load");

    assert_eq!(data.meshes.len(), 2);
    assert_eq!(data.load_diagnostics.len(), 1);
    assert_eq!(
        data.load_diagnostics[0].role,
        ModelLoadRole::Secondary
    );
    assert!(
        data.load_diagnostics[0]
            .candidates
            .iter()
            .any(|candidate| candidate.path == met
                && candidate.status == ModelLoadCandidateStatus::ParseError)
    );
}

#[test]
fn demihuman_load_reports_when_no_slot_exists() {
    let mut resource = MockAsyncResource::default();
    let error = futures_executor::block_on(load_chara_model_from_async_resource(
        &mut resource,
        &demihuman_request(),
    ))
    .expect_err("demihuman without any slot mdl must fail");
    assert!(format!("{error:#}").contains("no renderable model meshes"));
}
