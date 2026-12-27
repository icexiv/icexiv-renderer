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

#[test]
fn sgb_collection_composes_nested_shared_group_transforms_for_models_and_vfx() {
    use crate::assets::furniture::{
        SyntheticSgbAsset, SyntheticSgbInstance, synthetic_sgb_with_instances,
    };
    use glam::{EulerRot, Mat4, Quat, Vec3};

    let root = "bgcommon/hou/indoor/general/1026/asset/fun_b0_m1026.sgb";
    let child = "bgcommon/hou/indoor/general/1026/asset/fun_b0_m1026b.sgb";
    let half_pi = std::f32::consts::FRAC_PI_2;

    let mut resource = MockAsyncResource::default();
    resource.files.insert(
        root.to_string(),
        synthetic_sgb_with_instances(&[
            SyntheticSgbInstance {
                translation: [0.0, 0.897, 0.360],
                rotation: [0.0, half_pi, 0.0],
                scale: [2.0, 2.0, 2.0],
                asset: SyntheticSgbAsset::SharedGroup { path: child },
            },
            // Repeated same MDL at two distinct transforms must keep both placements.
            SyntheticSgbInstance {
                translation: [0.16, 0.245, 0.0],
                rotation: [0.0, 0.0, 0.0],
                scale: [1.0, 1.0, 1.0],
                asset: SyntheticSgbAsset::Background {
                    model_path: "bgcommon/hou/indoor/general/1026/bgparts/arm.mdl",
                    collision_path: "",
                },
            },
            SyntheticSgbInstance {
                translation: [-0.16, 0.245, 0.0],
                rotation: [0.0, std::f32::consts::PI, 0.0],
                scale: [1.0, 1.0, 1.0],
                asset: SyntheticSgbAsset::Background {
                    model_path: "bgcommon/hou/indoor/general/1026/bgparts/arm.mdl",
                    collision_path: "",
                },
            },
        ]),
    );
    resource.files.insert(
        child.to_string(),
        synthetic_sgb_with_instances(&[
            SyntheticSgbInstance {
                translation: [1.0, 0.5, 0.0],
                rotation: [0.0, 0.0, 0.0],
                scale: [0.5, 0.5, 0.5],
                asset: SyntheticSgbAsset::Background {
                    model_path: "bgcommon/hou/indoor/general/1026/bgparts/figurine.mdl",
                    collision_path: "",
                },
            },
            SyntheticSgbInstance {
                translation: [0.0, 0.25, 0.5],
                rotation: [0.0, 0.0, 0.0],
                scale: [0.5, 0.5, 0.5],
                asset: SyntheticSgbAsset::Vfx {
                    path: "bgcommon/hou/common/vfx/eff/igene_1026_u.avfx",
                    color: [149, 255, 184, 255],
                    is_auto_play: true,
                    speed: 0.5,
                },
            },
            SyntheticSgbInstance {
                translation: [0.0; 3],
                rotation: [0.0; 3],
                scale: [1.0; 3],
                asset: SyntheticSgbAsset::Vfx {
                    path: "bgcommon/hou/common/vfx/eff/igene_1026cu.avfx",
                    color: [255, 255, 255, 255],
                    is_auto_play: false,
                    speed: 1.0,
                },
            },
        ]),
    );

    let assets = futures_executor::block_on(collect_furniture_sgb_assets_from_async_resource(
        &resource, root,
    ))
    .expect("nested sgb should collect");

    assert_eq!(assets.model_instances.len(), 3);
    assert_eq!(assets.models.len(), 2);

    let parent = Mat4::from_scale_rotation_translation(
        Vec3::splat(2.0),
        Quat::from_euler(EulerRot::ZYX, 0.0, half_pi, 0.0),
        Vec3::new(0.0, 0.897, 0.360),
    );
    let expected_fig = parent
        * Mat4::from_scale_rotation_translation(
            Vec3::splat(0.5),
            Quat::IDENTITY,
            Vec3::new(1.0, 0.5, 0.0),
        );
    assert!(assets.model_instances[0].transform.abs_diff_eq(expected_fig, 1e-5));
    // Verify repeated arm.mdl retained both left and right placements.
    assert_eq!(assets.model_instances[1].path, assets.model_instances[2].path);
    assert!(
        assets.model_instances[1]
            .transform
            .w_axis
            .truncate()
            .abs_diff_eq(Vec3::new(0.16, 0.245, 0.0), 1e-5)
    );
    assert!(
        assets.model_instances[2]
            .transform
            .w_axis
            .truncate()
            .abs_diff_eq(Vec3::new(-0.16, 0.245, 0.0), 1e-5)
    );

    assert_eq!(assets.vfx_instances.len(), 2);
    let expected_vfx = parent
        * Mat4::from_scale_rotation_translation(
            Vec3::splat(0.5),
            Quat::IDENTITY,
            Vec3::new(0.0, 0.25, 0.5),
        );
    let auto_vfx = &assets.vfx_instances[0];
    assert_eq!(auto_vfx.path, "bgcommon/hou/common/vfx/eff/igene_1026_u.avfx");
    assert!(auto_vfx.is_auto_play);
    assert_eq!(auto_vfx.color, [149, 255, 184, 255]);
    assert_eq!(auto_vfx.speed, 0.5);
    assert!(auto_vfx.local_transform.abs_diff_eq(expected_vfx, 1e-5));
    assert!(!assets.vfx_instances[1].is_auto_play);
}

#[test]
fn transform_furniture_mesh_transforms_positions_normals_bitangents_bounds_and_mirrored_winding() {
    use super::furniture::transform_furniture_mesh;
    use crate::assets::model::{
        ModelMesh, ModelShapeInfo, ModelShapeTarget, ModelShapeVertexDelta, ModelVertex,
        calculate_model_bounds,
    };
    use glam::{Mat4, Quat, Vec3};

    let make_mesh = || ModelMesh {
        lod: Default::default(),
        path: "fun_b0_m1026c.mdl".into(),
        part_index: 0,
        mesh_category: Some("normal".into()),
        submesh: None,
        shape_influences: vec![],
        shape_targets: vec![ModelShapeTarget {
            shape: ModelShapeInfo {
                name: Some("s0".into()),
                index: 0,
                shape_index_mask: 0,
                shape_index_mask_hex: "0x0".into(),
                shape_mesh_index: 0,
                shape_value_count: 1,
            },
            vertex_deltas: vec![ModelShapeVertexDelta {
                vertex_index: 0,
                position: [1.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
            }],
        }],
        material_index: 0,
        material_slot: 0,
        material_name: "mt_a.mtrl".into(),
        color: [1.0; 3],
        bone_table: None,
        vertices: vec![
            ModelVertex {
                position: [1.0, 0.0, 0.0],
                normal: [1.0 / 2.0_f32.sqrt(), 1.0 / 2.0_f32.sqrt(), 0.0],
                bitangent: [1.0, 0.0, 0.0, 1.0],
                normal1: Some([0.0, 1.0, 0.0]),
                bitangent1: Some([0.0, 0.0, 1.0, -1.0]),
                color: [1.0; 4],
                uv0: [0.0; 2],
                uv1: [0.0; 2],
                uv2: [0.0; 2],
                uv3: [0.0; 2],
                texcoord2: None,
                texcoord5: None,
                flow0: None,
                flow1: None,
                color1: None,
                blend_weights: None,
                blend_indices: None,
            },
            ModelVertex {
                position: [0.0, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                bitangent: [0.0, 1.0, 0.0, 1.0],
                normal1: None,
                bitangent1: None,
                color: [1.0; 4],
                uv0: [0.0; 2],
                uv1: [0.0; 2],
                uv2: [0.0; 2],
                uv3: [0.0; 2],
                texcoord2: None,
                texcoord5: None,
                flow0: None,
                flow1: None,
                color1: None,
                blend_weights: None,
                blend_indices: None,
            },
            ModelVertex {
                position: [0.0, 0.0, 1.0],
                normal: [0.0, 0.0, 1.0],
                bitangent: [1.0, 0.0, 0.0, 1.0],
                normal1: None,
                bitangent1: None,
                color: [1.0; 4],
                uv0: [0.0; 2],
                uv1: [0.0; 2],
                uv2: [0.0; 2],
                uv3: [0.0; 2],
                texcoord2: None,
                texcoord5: None,
                flow0: None,
                flow1: None,
                color1: None,
                blend_weights: None,
                blend_indices: None,
            },
        ],
        indices: vec![0, 1, 2],
    };

    // 1. Non-uniform scale + rotation + translation (determinant > 0)
    let mut mesh = make_mesh();
    let trs = Mat4::from_scale_rotation_translation(
        Vec3::new(2.0, 1.0, 1.0),
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        Vec3::new(0.0, 0.897, 0.360),
    );
    transform_furniture_mesh(&mut mesh, trs);
    // Position: (1,0,0) -> scale (2,0,0) -> rotY 90° (0,0,-2) -> translate (0, 0.897, -1.640)
    assert!(
        Vec3::from_array(mesh.vertices[0].position)
            .abs_diff_eq(Vec3::new(0.0, 0.897, -1.640), 1e-5)
    );
    // Normal uses inverse-transpose: (1,1,0)/sqrt2 * diag(0.5, 1, 1) -> normalized (0.4472, 0.8944, 0) -> rotY 90° (0, 0.8944, -0.4472)
    let expected_normal = Vec3::new(0.0, 1.0, -0.5).normalize();
    assert!(
        Vec3::from_array(mesh.vertices[0].normal).abs_diff_eq(expected_normal, 1e-5),
        "got {:?}",
        mesh.vertices[0].normal
    );
    assert_eq!(mesh.vertices[0].bitangent[3], 1.0);
    assert_eq!(mesh.indices, [0, 1, 2]);
    let bounds = calculate_model_bounds(&[mesh]);
    assert!((bounds.min[1] - 0.897).abs() < 1e-5);
    assert!((bounds.max[1] - 1.897).abs() < 1e-5);

    // 2. Negative determinant (mirror on X) must flip winding and bitangent handedness
    let mut mirrored = make_mesh();
    transform_furniture_mesh(&mut mirrored, Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)));
    assert_eq!(mirrored.indices, [0, 2, 1]);
    assert_eq!(mirrored.vertices[0].bitangent[3], -1.0);
    assert_eq!(mirrored.vertices[0].bitangent1.unwrap()[3], 1.0);
}
