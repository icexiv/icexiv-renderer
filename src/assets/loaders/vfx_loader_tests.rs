use crate::assets::model::{LoadedModel, PackedModelId};
use crate::assets::resource::{AsyncResource, block_on_ready};
use std::collections::HashMap;
use super::vfx::{load_weapon_vfx_attachments_from_async_resource, load_weapon_vfx_attachments_from_resource, load_weapon_vfx_from_async_resource, load_weapon_vfx_from_resource};
use crate::assets::model::weapon_imc_path;


#[derive(Clone, Default)]
struct TestResource {
    files: HashMap<String, Vec<u8>>,
    failures: HashMap<String, String>,
    reads: std::cell::RefCell<Vec<String>>,
}

impl AsyncResource for TestResource {
    async fn read(&self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
        self.reads.borrow_mut().push(path.to_string());
        if let Some(error) = self.failures.get(path) {
            Err(crate::assets::resource::ResourceError::Io(std::io::Error::other(error.clone())))
        } else {
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| crate::assets::resource::ResourceError::FileNotFound {
                    path: path.to_owned(),
                })
        }
    }

}

impl crate::assets::resource::Resource for TestResource {
    fn read(&mut self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
        block_on_ready(AsyncResource::read(self, path))
    }
    fn exists(&mut self, path: &str) -> bool {
        self.files.contains_key(path)
    }
}



fn model(body: u16) -> LoadedModel {
    LoadedModel {
        item_id: 42,
        item_name: "VFX loader test".to_string(),
        model_main: PackedModelId::from_raw(64 | (2 << 16) | (1 << 32)),
        model_sub: None,
        stain_ids: [0; 2],
        load_diagnostics: Vec::new(),
        loaded_paths: vec!["common/staining.stm".to_string(), mdl_path(body)],
        bounds: Default::default(),
        materials: Vec::new(),
        textures: Vec::new(),
        meshes: Vec::new(),
    }
}

fn mdl_path(body: u16) -> String {
    format!("chara/weapon/w0064/obj/body/b{body:04}/model/w0064b{body:04}.mdl")
}

fn imc_path(body: u16) -> String {
    crate::assets::weapon_body_imc_path(64, body)
}

fn avfx_path(body: u16, candidate: usize) -> String {
    crate::assets::weapon_vfx_avfx_candidate_paths(64, body, 1)[candidate]
        .1
        .clone()
}

fn imc(vfx: u8) -> Vec<u8> {
    // One variant, with no VFX in the default subset.
    vec![1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, vfx, 0]
}

fn block(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut tag = [b' '; 4];
    tag[..name.len()].copy_from_slice(name.as_bytes());
    tag.reverse();
    let mut bytes = tag.to_vec();
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

fn avfx(textures: &[&str]) -> Vec<u8> {
    let children: Vec<u8> = textures
        .iter()
        .flat_map(|path| block("Tex", format!("{path}\0").as_bytes()))
        .collect();
    block("AVFX", &children)
}

fn mdl(translate: [f32; 3]) -> Vec<u8> {
    // Complete minimal Win32 MDL with 1 LOD and 1 ElementId.
    let mut bytes = vec![0; 68 + 8 + 56];
    bytes[..4].copy_from_slice(&0x0100_0006_u32.to_le_bytes());
    bytes[64] = 1; // file_header.lod_count = 1
    // String table: 1 empty NUL-terminated string ("\0") so offset 0 is valid.
    bytes[68..70].copy_from_slice(&1_u16.to_le_bytes());
    bytes[72..76].copy_from_slice(&1_u32.to_le_bytes());
    let mut out = bytes[..76].to_vec();
    out.push(0); // string table byte "\0"
    let model_header_start = out.len();
    out.resize(model_header_start + 56, 0);
    out[model_header_start + 22] = 1; // model_header.lod_count = 1
    out[model_header_start + 24..model_header_start + 26].copy_from_slice(&1_u16.to_le_bytes()); // element_id_count = 1
    // ElementId record (32 bytes)
    out.extend_from_slice(&4_u32.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    for value in translate.into_iter().chain([0.1_f32, 0.2, 0.3]) {
        out.extend_from_slice(&value.to_le_bytes());
    }
    // 3 LOD headers (3 * 60 bytes) + submesh bone map len (4) + padding (1) + 4 bounding boxes (4 * 32)
    out.resize(out.len() + 3 * 60 + 4 + 1 + 4 * 32, 0);
    let runtime_size = (out.len() - 68) as u32;
    out[8..12].copy_from_slice(&runtime_size.to_le_bytes());
    out
}

fn texture() -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes[..4].copy_from_slice(&0x0080_0000_u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&0x1450_u32.to_le_bytes());
    for offset in [8, 10, 12, 14] {
        bytes[offset..offset + 2].copy_from_slice(&1_u16.to_le_bytes());
    }
    bytes[28..32].copy_from_slice(&80_u32.to_le_bytes());
    bytes.extend_from_slice(&[255; 4]);
    bytes
}

fn texture_with_truncated_mip() -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes[..4].copy_from_slice(&0x0080_0000_u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&0x1131_u32.to_le_bytes());
    bytes[8..10].copy_from_slice(&2_u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&2_u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&1_u16.to_le_bytes());
    bytes[14] = 2;
    bytes[28..32].copy_from_slice(&80_u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&84_u32.to_le_bytes());
    bytes.extend_from_slice(&[255; 4]);
    bytes
}

fn resource(body: u16) -> TestResource {
    TestResource {
        files: HashMap::from([
            (imc_path(body), imc(1)),
            (avfx_path(body, 0), avfx(&[])),
            (mdl_path(body), mdl([1.0, 2.0, 3.0])),
        ]),
        ..Default::default()
    }
}

fn load(
    resource: &mut TestResource,
    model: &LoadedModel,
    asynchronous: bool,
) -> anyhow::Result<Option<crate::assets::WeaponVfxData>> {
    if asynchronous {
        futures_executor::block_on(load_weapon_vfx_from_async_resource(resource, model))
    } else {
        load_weapon_vfx_from_resource(resource, model)
    }
}

fn load_attachments(
    resource: &mut TestResource,
    model: &LoadedModel,
    asynchronous: bool,
) -> anyhow::Result<Option<crate::assets::WeaponVfxAttachments>> {
    if asynchronous {
        futures_executor::block_on(load_weapon_vfx_attachments_from_async_resource(
            resource, model,
        ))
    } else {
        load_weapon_vfx_attachments_from_resource(resource, model)
    }
}

fn add_secondary(
    model: &mut LoadedModel,
    resource: &mut TestResource,
) -> (String, String, String) {
    model.model_sub = Some(PackedModelId::from_raw(65 | (2 << 16) | (2 << 32)));
    let mdl = "chara/weapon/w0065/obj/body/b0001/model/w0065b0001.mdl".to_string();
    let imc_path = crate::assets::weapon_body_imc_path(65, 1);
    let avfx_path = crate::assets::weapon_vfx_avfx_candidate_paths(65, 1, 2)[0]
        .1
        .clone();
    let mut imc = imc(0);
    imc[..2].copy_from_slice(&2_u16.to_le_bytes());
    imc.extend_from_slice(&[1, 0, 0, 0, 2, 0]);
    model.loaded_paths.push(mdl.clone());
    resource.files.extend([
        (mdl.clone(), self::mdl([7.0, 8.0, 9.0])),
        (imc_path.clone(), imc),
        (avfx_path.clone(), avfx(&["vfx/secondary.atex"])),
    ]);
    (mdl, imc_path, avfx_path)
}

#[test]
fn attachments_use_each_loaded_body_variant_and_bind_table() {
    for asynchronous in [false, true] {
        let mut model = model(1);
        let mut resource = resource(1);
        let (secondary_mdl, secondary_imc, secondary_avfx) =
            add_secondary(&mut model, &mut resource);
        let vfx = load_attachments(&mut resource, &model, asynchronous)
            .unwrap()
            .unwrap();
        assert_eq!(vfx.attachments.len(), 2);
        let primary = &vfx.attachments[0];
        let secondary = &vfx.attachments[1];
        assert_eq!(
            vfx.model_skin_targets.model_skin_target_path(2),
            Some(primary.model_path.as_str())
        );
        assert_eq!(
            vfx.model_skin_targets.model_skin_target_path(4),
            Some(secondary.model_path.as_str())
        );
        assert_eq!(vfx.model_skin_targets.model_skin_target_path(1), None);
        assert_eq!(vfx.model_skin_targets.model_skin_target_path(6), None);
        assert_eq!(primary.model_path, mdl_path(1));
        assert_eq!(primary.data.avfx_path, avfx_path(1, 0));
        assert_eq!(primary.data.bind_points[0].translate, [1.0, 2.0, 3.0]);
        assert_eq!(secondary.model_path, secondary_mdl);
        assert_eq!(secondary.data.avfx_path, secondary_avfx);
        assert_eq!(secondary.data.vfx_id, 2);
        assert_eq!(secondary.data.bind_points[0].translate, [7.0, 8.0, 9.0]);
        assert_eq!(secondary.data.textures, [None]);
        assert!(resource.reads.borrow().contains(&secondary_imc));
        let messages = vfx.all_diagnostics().collect::<Vec<_>>();
        assert!(
            messages
                .iter()
                .any(|message| message.contains(&secondary_mdl)
                    && message.contains("vfx/secondary.atex"))
        );
        assert!(resource.reads.borrow().iter().all(|path| !path.contains("/b0002/")));
    }
}

#[test]
fn paired_offhands_share_imc_but_use_their_own_effect_and_bind_points() {
    for asynchronous in [false, true] {
        for main_id in [326_u16, 1626, 1826, 2626, 3026, 3126] {
            let off_id = main_id + 50;
            let path =
                |id| format!("chara/weapon/w{id:04}/obj/body/b0001/model/w{id:04}b0001.mdl");
            let mut model = model(1);
            model.model_main =
                PackedModelId::from_raw(u64::from(main_id) | (1 << 16) | (1 << 32));
            model.model_sub = Some(PackedModelId::from_raw(
                u64::from(off_id) | (2 << 16) | (1 << 32),
            ));
            model.loaded_paths = vec![path(main_id), path(off_id)];
            let shared_imc = crate::assets::weapon_body_imc_path(main_id, 1);
            let main_avfx = crate::assets::weapon_vfx_avfx_candidate_paths(main_id, 1, 1)[0]
                .1
                .clone();
            let off_avfx = crate::assets::weapon_vfx_avfx_candidate_paths(off_id, 1, 1)[0]
                .1
                .clone();
            let mut resource = TestResource {
                files: HashMap::from([
                    (shared_imc.clone(), imc(1)),
                    (main_avfx.clone(), avfx(&[])),
                    (off_avfx.clone(), avfx(&[])),
                    (path(main_id), mdl([1.0, 2.0, 3.0])),
                    (path(off_id), mdl([7.0, 8.0, 9.0])),
                ]),
                ..Default::default()
            };
            let vfx = load_attachments(&mut resource, &model, asynchronous)
                .unwrap()
                .unwrap();
            assert_eq!(vfx.attachments.len(), 2);
            assert_eq!(vfx.attachments[1].model_path, path(off_id));
            assert_eq!(vfx.model_skin_targets.model_skin_target_path(2), Some(path(main_id).as_str()));
            assert_eq!(vfx.model_skin_targets.model_skin_target_path(4), Some(path(off_id).as_str()));
            assert_eq!(vfx.attachments[1].data.avfx_path, off_avfx);
            assert_eq!(
                vfx.attachments[1].data.bind_points[0].translate,
                [7.0, 8.0, 9.0]
            );
            assert_eq!(
                resource
                    .reads.borrow()
                    .iter()
                    .filter(|path| *path == &shared_imc)
                    .count(),
                2
            );
            assert!(
                !resource
                    .reads.borrow()
                    .contains(&crate::assets::weapon_body_imc_path(off_id, 1))
            );
            // A missing offhand effect must not reuse the mainhand AVFX.
            resource.files.remove(&off_avfx);
            let vfx = load_attachments(&mut resource, &model, asynchronous)
                .unwrap()
                .unwrap();
            assert_eq!(vfx.attachments.len(), 1);
            assert_eq!(vfx.model_skin_targets.model_skin_target_path(4), Some(path(off_id).as_str()));
            assert!(vfx.diagnostics[0].contains(&off_avfx));
        }
    }
}

#[test]
fn imc_sharing_ranges_exclude_other_offhand_types() {
    for (start, end) in [
        (351, 400),
        (1651, 1700),
        (1851, 1900),
        (2651, 2700),
        (3051, 3100),
        (3151, 3200),
    ] {
        for id in [start, end] {
            assert_eq!(
                weapon_imc_path(id, 9),
                crate::assets::weapon_body_imc_path(id - 50, 9)
            );
        }
        for id in [start - 1, end + 1] {
            assert_eq!(
                weapon_imc_path(id, 9),
                crate::assets::weapon_body_imc_path(id, 9)
            );
        }
    }
    for id in [675, 2075, 2175, 2275, 2375, 2975] {
        assert_eq!(
            weapon_imc_path(id, 9),
            crate::assets::weapon_body_imc_path(id, 9)
        );
    }
}

#[test]
fn attachments_retain_partial_success_in_either_direction() {
    for asynchronous in [false, true] {
        for broken_primary in [false, true] {
            let mut model = model(1);
            let mut resource = resource(1);
            let (secondary_mdl, secondary_imc, _) = add_secondary(&mut model, &mut resource);
            let broken_path = if broken_primary {
                imc_path(1)
            } else {
                secondary_imc
            };
            resource.files.insert(broken_path.clone(), vec![0]);
            let vfx = load_attachments(&mut resource, &model, asynchronous)
                .unwrap()
                .unwrap();
            assert_eq!(vfx.attachments.len(), 1);
            assert_eq!(vfx.model_skin_targets.model_skin_target_path(2), Some(mdl_path(1).as_str()));
            assert_eq!(vfx.model_skin_targets.model_skin_target_path(4), Some(secondary_mdl.as_str()));
            assert_eq!(
                vfx.attachments[0].model_path,
                if broken_primary {
                    secondary_mdl
                } else {
                    mdl_path(1)
                }
            );
            assert_eq!(vfx.diagnostics.len(), 1);
            assert!(vfx.diagnostics[0].contains(&broken_path));
        }
    }
}

#[test]
fn attachments_support_secondary_only_and_report_failure_without_success() {
    for asynchronous in [false, true] {
        let mut model = model(1);
        let mut resource = resource(1);
        let (secondary_mdl, secondary_imc, _) = add_secondary(&mut model, &mut resource);
        resource.files.insert(imc_path(1), imc(0));
        let vfx = load_attachments(&mut resource, &model, asynchronous)
            .unwrap()
            .unwrap();
        assert_eq!(vfx.attachments.len(), 1);
        assert_eq!(vfx.attachments[0].model_path, secondary_mdl);
        assert_eq!(vfx.model_skin_targets.model_skin_target_path(2), Some(mdl_path(1).as_str()));
        assert_eq!(vfx.model_skin_targets.model_skin_target_path(4), Some(secondary_mdl.as_str()));
        resource.files.insert(secondary_imc.clone(), vec![0]);
        let error = load_attachments(&mut resource, &model, asynchronous).unwrap_err();
        assert!(format!("{error:#}").contains(&secondary_imc));
        resource.files.remove(&secondary_imc);
        assert!(
            load_attachments(&mut resource, &model, asynchronous)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn attachments_ignore_undeclared_unloaded_and_duplicate_secondary_models() {
    for asynchronous in [false, true] {
        for scenario in 0..3 {
            let mut model = model(1);
            let mut resource = resource(1);
            let (secondary_mdl, _, _) = add_secondary(&mut model, &mut resource);
            match scenario {
                0 => model.model_sub = None,
                1 => model.loaded_paths.retain(|path| path != &secondary_mdl),
                _ => model.model_sub = Some(model.model_main),
            }
            let vfx = load_attachments(&mut resource, &model, asynchronous)
                .unwrap()
                .unwrap();
            assert_eq!(vfx.attachments.len(), 1);
            assert_eq!(vfx.model_skin_targets.model_skin_target_path(4), None);
            assert!(resource.reads.borrow().iter().all(|path| !path.contains("w0065")));
        }
    }
}

#[test]
fn no_mount_does_not_search_another_body() {
    for asynchronous in [false, true] {
        for imc_bytes in [None, Some(imc(0))] {
            let mut resource = resource(1);
            if let Some(bytes) = imc_bytes {
                resource.files.insert(imc_path(2), bytes);
            }
            assert!(
                load(&mut resource, &model(2), asynchronous)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(*resource.reads.borrow(), [imc_path(2)]);
        }
    }
}

#[test]
fn malformed_imc_reports_path_and_cause() {
    for asynchronous in [false, true] {
        let mut resource = resource(1);
        resource.files.insert(imc_path(2), vec![0]);
        let error = load(&mut resource, &model(2), asynchronous).unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains(&imc_path(2)) && message.contains("imc too short"));
        assert_eq!(*resource.reads.borrow(), [imc_path(2)]);
    }
}

#[test]
fn broken_mount_reports_all_candidates_without_borrowing_another_body() {
    for asynchronous in [false, true] {
        for malformed in [false, true] {
            let mut resource = resource(1);
            resource.files.insert(imc_path(2), imc(1));
            if malformed {
                resource.files.insert(avfx_path(2, 0), vec![0]);
            }
            let message = format!(
                "{:#}",
                load(&mut resource, &model(2), asynchronous).unwrap_err()
            );
            assert!(message.contains(&imc_path(2)));
            for index in 0..4 {
                assert!(message.contains(&avfx_path(2, index)));
            }
            if malformed {
                assert!(message.contains("failed to parse AVFX"));
            }
            assert!(resource.reads.borrow().iter().all(|path| path.contains("/b0002/")));
        }
    }
}

#[test]
fn filename_fallback_retains_errors_warnings_and_texture_slots() {
    for asynchronous in [false, true] {
        let mut resource = resource(2);
        resource.files.insert(avfx_path(2, 0), vec![0]);
        let textures = ["vfx/missing.atex", "vfx/corrupt.atex", "vfx/good.atex"];
        let mut children = block("TxCn", &2_u32.to_le_bytes());
        for path in textures {
            children.extend(block("Tex", format!("{path}\0").as_bytes()));
        }
        resource
            .files
            .insert(avfx_path(2, 2), block("AVFX", &children));
        resource.files.insert(textures[1].to_string(), vec![0]);
        resource.files.insert(textures[2].to_string(), texture());
        let vfx = load(&mut resource, &model(2), asynchronous)
            .unwrap()
            .unwrap();
        assert_eq!(vfx.avfx_path, avfx_path(2, 2));
        assert_eq!(vfx.vfx_id, 1);
        assert!(
            vfx.diagnostics
                .iter()
                .any(|message| message.contains(&avfx_path(2, 0)))
        );
        assert!(
            !vfx.diagnostics
                .iter()
                .any(|message| message.contains(&avfx_path(2, 1)))
        );
        assert!(
            vfx.file
                .warnings
                .iter()
                .any(|message| message.contains("TxCn"))
        );
        assert_eq!(vfx.textures.len(), 3);
        assert!(vfx.textures[0].is_none() && vfx.textures[1].is_none());
        assert_eq!(vfx.textures[2].as_ref().unwrap().rgba, [255; 4]);
        assert_eq!(vfx.bind_points[0].id, 4);
        assert_eq!(vfx.bind_points[0].rotate, [0.1, 0.2, 0.3]);
        for path in &textures[..2] {
            assert!(vfx.diagnostics.iter().any(|message| message.contains(path)));
        }
    }
}

#[test]
fn vfx_loader_reports_incomplete_source_mip_chains() {
    for asynchronous in [false, true] {
        let mut resource = resource(1);
        let path = "vfx/truncated-mips.atex";
        resource.files.insert(avfx_path(1, 0), avfx(&[path]));
        resource
            .files
            .insert(path.to_string(), texture_with_truncated_mip());
        let vfx = load(&mut resource, &model(1), asynchronous)
            .unwrap()
            .unwrap();
        let texture = vfx.textures[0].as_ref().expect("base mip decoded");
        assert_eq!(texture.source_mip_count, 2);
        assert_eq!(texture.decoded_mip_count(), 1);
        assert!(vfx.diagnostics.iter().any(|message| {
            message.contains(path) && message.contains("decoded 1/2 levels")
        }));
    }
}

#[test]
fn resolved_primary_model_selects_both_mount_and_bind_points() {
    for asynchronous in [false, true] {
        let mut resource = resource(1);
        resource.files.extend([
            (imc_path(2), imc(1)),
            (avfx_path(2, 0), avfx(&[])),
            (mdl_path(2), mdl([9.0; 3])),
        ]);
        let mut model = model(1);
        model.loaded_paths.push(mdl_path(2));
        let vfx = load(&mut resource, &model, asynchronous).unwrap().unwrap();
        assert_eq!(vfx.avfx_path, avfx_path(1, 0));
        assert_eq!(vfx.bind_points[0].translate, [1.0, 2.0, 3.0]);
        assert!(vfx.skeleton.is_none());
        assert_eq!(
            vfx.diagnostics,
            [format!(
                "VFX owner skeleton unavailable: {}",
                crate::assets::weapon_skeleton_path(64)
            )]
        );
        assert!(resource.reads.borrow().iter().all(|path| path.contains("/b0001/")));
    }
}

#[test]
fn vfx_loader_keeps_model_and_bind_points_when_owner_skeleton_is_bad() {
    for asynchronous in [false, true] {
        for corrupt in [false, true] {
            let mut resource = resource(2);
            let path = crate::assets::weapon_skeleton_path(64);
            if corrupt {
                resource.files.insert(path.clone(), vec![0; 16]);
            }
            let vfx = load(&mut resource, &model(2), asynchronous)
                .unwrap()
                .unwrap();
            assert!(vfx.skeleton.is_none());
            assert_eq!(vfx.bind_points[0].translate, [1.0, 2.0, 3.0]);
            assert!(
                vfx.diagnostics
                    .iter()
                    .any(|message| message.contains(&path))
            );
            assert!(resource.reads.borrow().contains(&path));
            assert!(
                !path.contains("b0002"),
                "MDL body does not select base skeleton body"
            );
        }
    }
}

#[test]
fn bind_point_failures_are_reported_without_using_another_model() {
    for asynchronous in [false, true] {
        for missing in [false, true] {
            let mut resource = resource(2);
            resource.files.insert(mdl_path(1), mdl([9.0; 3]));
            if missing {
                resource.files.remove(&mdl_path(2));
            } else {
                resource.files.insert(mdl_path(2), vec![0]);
            }
            let vfx = load(&mut resource, &model(2), asynchronous)
                .unwrap()
                .unwrap();
            assert!(vfx.bind_points.is_empty());
            assert!(
                vfx.diagnostics
                    .iter()
                    .any(|message| message.contains(&mdl_path(2)))
            );
            assert!(!resource.reads.borrow().contains(&mdl_path(1)));
        }
    }
}

#[test]
fn absent_or_unrelated_primary_model_is_an_error() {
    for asynchronous in [false, true] {
        for paths in [Vec::new(), vec!["chara/unrelated.mdl".to_string()]] {
            let mut resource = resource(2);
            let mut model = model(2);
            model.loaded_paths = paths;
            assert!(load(&mut resource, &model, asynchronous).is_err());
            assert!(resource.reads.borrow().is_empty());
        }
    }
}

#[test]
fn equipment_style_gloves_do_not_search_weapon_bodies() {
    for asynchronous in [false, true] {
        let mut resource = resource(2);
        let mut model = model(2);
        model.model_main = PackedModelId::from_raw(8822 | (1 << 16));
        model.loaded_paths = vec!["chara/equipment/e8822/model/c0101e8822_glv.mdl".to_string()];
        assert!(load(&mut resource, &model, asynchronous).unwrap().is_none());
        assert!(resource.reads.borrow().is_empty());
    }
}

#[test]
fn imc_read_failure_is_not_treated_as_an_absent_mount() {
    for asynchronous in [false, true] {
        let mut resource = resource(2);
        resource
            .failures
            .insert(imc_path(2), "permission revoked".to_string());
        let message = format!(
            "{:#}",
            load(&mut resource, &model(2), asynchronous).unwrap_err()
        );
        assert!(message.contains(&imc_path(2)));
        if asynchronous {
            assert!(message.contains("permission revoked"));
        }
        assert_eq!(*resource.reads.borrow(), [imc_path(2)]);
    }
}

#[test]
fn default_optional_read_does_not_guess_absence_from_error_text() {
    struct UnknownFailure;
    impl AsyncResource for UnknownFailure {
        async fn read(&self, _: &str) -> crate::assets::resource::Result<Vec<u8>> {
            Err(crate::assets::resource::ResourceError::Other("not found or permission denied".into()))
        }
    }
    let error = futures_executor::block_on(load_weapon_vfx_from_async_resource(
        &mut UnknownFailure,
        &model(2),
    ))
    .unwrap_err();
    let message = format!("{error:#}");
    assert!(message.contains(&imc_path(2)));
    assert!(message.contains("not found or permission denied"));
}

#[test]
fn filename_fallback_preserves_read_failures_but_ignores_confirmed_absence() {
    for asynchronous in [false, true] {
        let mut resource = resource(2);
        resource
            .failures
            .insert(avfx_path(2, 0), "permission revoked".to_string());
        resource.files.insert(avfx_path(2, 2), avfx(&[]));
        let vfx = load(&mut resource, &model(2), asynchronous)
            .unwrap()
            .unwrap();
        assert_eq!(vfx.avfx_path, avfx_path(2, 2));
        assert_eq!(vfx.diagnostics.len(), 2, "{:?}", vfx.diagnostics);
        assert!(vfx.diagnostics[1].contains(&crate::assets::weapon_skeleton_path(64)));
        assert!(vfx.diagnostics[0].contains(&avfx_path(2, 0)));
        if asynchronous {
            assert!(vfx.diagnostics[0].contains("permission revoked"));
        }
    }
}

#[test]
fn asynchronous_read_failure_retains_resource_error() {
    let mut resource = resource(2);
    resource
        .failures
        .insert(avfx_path(2, 0), "permission revoked".to_string());
    let message = format!("{:#}", load(&mut resource, &model(2), true).unwrap_err());
    assert!(message.contains(&avfx_path(2, 0)));
    assert!(message.contains("permission revoked"));
}
