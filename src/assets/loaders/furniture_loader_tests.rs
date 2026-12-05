use crate::assets::furniture::{FurnitureCatalogItem, FurnitureModelKind};
use crate::assets::resource::AsyncResource;
use std::collections::HashMap;
use super::furniture::{FurnitureModelLoadRequest, collect_furniture_sgb_assets_from_async_resource, load_furniture_model_from_async_resource};

use crate::assets::furniture::synthetic_sgb;

#[derive(Default)]
struct MockAsyncResource {
    files: HashMap<String, Vec<u8>>,
}

impl MockAsyncResource {
    fn with_sgb(mut self, path: &str, entries: &[&str]) -> Self {
        self.files.insert(path.to_string(), synthetic_sgb(entries));
        self
    }
}

impl AsyncResource for MockAsyncResource {
    async fn read(&self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
        self.files.get(path).cloned().ok_or_else(|| crate::assets::resource::ResourceError::FileNotFound { path: path.to_owned() })
    }
}

fn furniture_request() -> FurnitureModelLoadRequest {
    FurnitureModelLoadRequest {
        item_id: 19770,
        item_name: "测试木桌".to_string(),
        kind: FurnitureModelKind::Indoor,
        model_key: 1,
    }
}

#[test]
fn furniture_request_builds_sgb_path_and_loads_from_catalog_item() {
    let request = furniture_request();
    assert_eq!(
        request.sgb_path(),
        "bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001.sgb"
    );

    let item = FurnitureCatalogItem {
        id: 9710,
        kind: FurnitureModelKind::Outdoor,
        name: "测试庭具石灯".to_string(),
        icon: 59002,
        model_key: 1234,
    };
    let request = FurnitureModelLoadRequest::from(&item);
    assert_eq!(
        request,
        FurnitureModelLoadRequest {
            item_id: 9710,
            item_name: "测试庭具石灯".to_string(),
            kind: FurnitureModelKind::Outdoor,
            model_key: 1234,
        }
    );
    assert_eq!(
        request.sgb_path(),
        "bgcommon/hou/outdoor/general/1234/asset/gar_b0_m1234.sgb"
    );
}

#[test]
fn sgb_collection_merges_related_sgbs_and_guards_cycles() {
    let root = "bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001.sgb";
    let related_a = "bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001_a.sgb";
    let related_b = "bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001_b.sgb";
    let mut resource = MockAsyncResource::default()
        .with_sgb(
            root,
            &[
                "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
                "bgcommon/hou/indoor/general/0001/material/v0001/mt_fun_b0_m0001_a.mtrl",
                related_a,
                related_b,
            ],
        )
        // related_a 回指 root 并重复引用 related_b，验证 scanned set 防环与去重。
        .with_sgb(
            related_a,
            &[
                "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001_a.mdl",
                root,
                related_b,
            ],
        )
        .with_sgb(
            related_b,
            &[
                "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001_a.mdl",
                "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001_b.mdl",
            ],
        );

    let assets = futures_executor::block_on(collect_furniture_sgb_assets_from_async_resource(
        &mut resource,
        root,
    ))
    .expect("sgb assets should load");

    assert_eq!(
        assets.models,
        [
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001_a.mdl",
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001_b.mdl",
        ]
    );
    assert_eq!(
        assets.files,
        ["bgcommon/hou/indoor/general/0001/material/v0001/mt_fun_b0_m0001_a.mtrl"]
    );
    assert_eq!(assets.scanned_sgbs, [root, related_a, related_b]);
}

#[test]
fn sgb_collection_skips_missing_related_but_not_missing_root() {
    let root = "bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001.sgb";
    let mut resource = MockAsyncResource::default().with_sgb(
        root,
        &[
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
            "bgcommon/hou/indoor/general/0001/asset/missing.sgb",
        ],
    );

    let assets = futures_executor::block_on(collect_furniture_sgb_assets_from_async_resource(
        &mut resource,
        root,
    ))
    .expect("missing related sgb should be skipped");
    assert_eq!(assets.scanned_sgbs, [root]);
    assert_eq!(assets.models.len(), 1);

    let mut empty = MockAsyncResource::default();
    let error = futures_executor::block_on(collect_furniture_sgb_assets_from_async_resource(
        &mut empty, root,
    ))
    .expect_err("missing root sgb must fail");
    assert!(error.contains(root));
}

#[test]
fn furniture_load_reports_sgb_without_models() {
    let root = "bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001.sgb";
    let mut resource = MockAsyncResource::default().with_sgb(root, &[]);

    let error = futures_executor::block_on(load_furniture_model_from_async_resource(
        &mut resource,
        &furniture_request(),
    ))
    .expect_err("sgb without mdl references must fail");
    assert!(format!("{error:#}").contains("references no MDL"));
}

#[test]
fn furniture_load_reports_missing_sgb() {
    let mut resource = MockAsyncResource::default();
    let error = futures_executor::block_on(load_furniture_model_from_async_resource(
        &mut resource,
        &furniture_request(),
    ))
    .expect_err("missing sgb must fail");
    assert!(
        format!("{error:#}")
            .contains("bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001.sgb")
    );
}
